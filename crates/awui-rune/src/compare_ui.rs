//! Compare agents (`CompareDialog.tsx`): one prompt, several runs, each an agent, a model and a level on the composer's own
//! pickers, added with a plus. Any of them may repeat, so a comparison can hold the model still and change the agent, or
//! the other way round (`awui_view::compare_runs`). The server gives every run its own worktree and chat and reports each
//! one's start failure; the started chats open at once, and the dialog stays only to say what failed. Nothing merges by
//! itself, and a press repeated after a lost answer reuses the request's idempotency key.

use awui_api::{CompareRequest, HarnessStatus, ModelCatalog, compare_name_ok};
use awui_view::compare_runs::{self as runs, Catalogs, CompareRun, MAX_COMPARE_RUNS, MIN_COMPARE_RUNS};
use rune::{El, GrowthSpec, TextEdit, Transition, col, el, row, text};
use rune_kit::{TextArea, TextInput};

use crate::pick_pill::Part;
use crate::picker_ui::PickerHost;
use crate::theme::{self, Theme};
use crate::ui::{SmallTone, icon_button, icons};
use crate::State;

/// Each run's chip keys: its agent, its model and its level. Menus hang on a key, and a key is fixed text.
const CHIPS: [[&str; 3]; MAX_COMPARE_RUNS] = [
    ["compare-agent-1", "compare-model-1", "compare-effort-1"],
    ["compare-agent-2", "compare-model-2", "compare-effort-2"],
    ["compare-agent-3", "compare-model-3", "compare-effort-3"],
    ["compare-agent-4", "compare-model-4", "compare-effort-4"],
    ["compare-agent-5", "compare-model-5", "compare-effort-5"],
    ["compare-agent-6", "compare-model-6", "compare-effort-6"],
    ["compare-agent-7", "compare-model-7", "compare-effort-7"],
    ["compare-agent-8", "compare-model-8", "compare-effort-8"],
];

pub(crate) fn model_chip(run: usize) -> &'static str { CHIPS[run.min(MAX_COMPARE_RUNS - 1)][1] }

/// What the dialog keeps.
pub struct CompareState {
    pub open: bool,
    pub runs: Vec<CompareRun>,
    /// What each named agent offers in this project, once read.
    pub catalogs: Catalogs,
    /// The agents whose list is being read.
    pub loading: std::collections::BTreeSet<String>,
    /// The open chip menu: a run's place, and "agent" or "effort" (the model picker is `State.picker`'s own).
    pub menu: Option<(usize, &'static str)>,
    pub effort_stop: usize,
    /// The prompt card's field that has the keys.
    pub focus: Option<&'static str>,
    /// Only a read this opening asked for may land.
    pub seq: u64,
    pub name: TextEdit,
    pub base: TextEdit,
    pub prompt: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// Each run that could not start, as "<run>: <why>".
    pub failures: Vec<String>,
}

impl Default for CompareState {
    fn default() -> Self {
        CompareState {
            open: false, runs: Vec::new(), catalogs: Default::default(), loading: Default::default(), menu: None, effort_stop: 0, focus: None, seq: 0,
            name: TextEdit::new("compare"), base: TextEdit::new("HEAD"), prompt: TextEdit::new(""), busy: false, error: None, failures: Vec::new(),
        }
    }
}

/// What the worker sends back: the agents for an opening dialog, or a comparison's started chats and failures.
pub enum Reply {
    Agents(Vec<HarnessStatus>),
    Started(Result<(Vec<String>, Vec<String>), String>),
}

/// The harnesses a window with no server offers.
pub fn sample_agents() -> Vec<HarnessStatus> {
    [("pi", "Pi"), ("claude", "Claude Code"), ("codex", "Codex"), ("opencode", "OpenCode")].into_iter().map(|(id, name)| {
        let mut harness = crate::harness_fixture(true, id, name);
        harness.capabilities.supports_thinking_level = true;
        harness.capabilities.supports_project_folders = true;
        harness
    }).collect()
}

/// What each sample agent offers: one model under three agents' own ids for it, as the real ones list them.
fn sample_catalog(harness: &str) -> ModelCatalog {
    let model = |key: &str, id: &str, name: &str, provider: &str| serde_json::json!({ "key": key, "id": id, "name": name, "provider": provider });
    let models = match harness {
        "claude" => vec![model("sonnet", "claude-sonnet-5-5", "Sonnet 5.5", "anthropic"), model("opus", "claude-opus-5-5", "Opus 5.5", "anthropic")],
        "codex" => vec![model("gpt-6-luna", "gpt-6-luna", "GPT-6 Luna", "openai")],
        _ => vec![model("go/deepseek-v4.1-flash", "deepseek-v4.1-flash", "DeepSeek V4.1 Flash", "go"), model("cc/claude-sonnet-5.5", "anthropic/claude-sonnet-5.5", "Sonnet 5.5", "cc")],
    };
    let default = models[0]["key"].clone();
    serde_json::from_value(serde_json::json!({ "models": models, "thinkingLevels": ["low", "medium", "high"], "defaultModel": { "model": default, "thinkingLevel": "medium" } })).unwrap_or_default()
}

/// The chat's own agent and model, else the start screen's.
fn own(s: &State) -> (Option<String>, Option<String>) {
    match &s.session {
        Some(session) => (session.value["harnessId"].as_str().map(str::to_string), session.value["config"]["model"].as_str().map(str::to_string)),
        None => (Some(s.start.harness.clone()).filter(|id| !id.is_empty()), s.start.model.clone()),
    }
}

/// The agents that can run, and the rows they open the dialog with.
pub(crate) fn offer(s: &mut State, agents: Vec<HarnessStatus>) {
    let (harness, model) = own(s);
    let available: Vec<String> = agents.iter().filter(|h| h.available && h.enabled != Some(false)).map(|h| h.id.clone()).collect();
    s.harnesses = agents;
    s.compare.runs = runs::first_runs(&available, harness.as_deref(), model.as_deref());
    read_missing(s);
}

/// The server a comparison is asked of, and the project it runs in.
pub(crate) fn target(s: &State) -> Option<(awui_client::Client, String)> {
    s.session.as_ref().and_then(|x| x.file_client()).or_else(|| s.start_client().zip(s.start.workspace.as_ref().map(|w| w.id.clone())))
}

/// Read the list of every agent a run names, once each.
fn read_missing(s: &mut State) {
    let named: std::collections::BTreeSet<String> = s.compare.runs.iter().map(|run| run.harness_id.clone()).collect();
    for harness in named {
        if !s.compare.catalogs.contains_key(&harness) && !s.compare.loading.contains(&harness) { read_models(s, &harness, false); }
    }
}

pub(crate) fn read_models(s: &mut State, harness: &str, fresh: bool) {
    let seq = s.compare.seq;
    let Some((client, workspace)) = target(s) else {
        landed(s, seq, harness, Ok(sample_catalog(harness)));
        return;
    };
    s.compare.loading.insert(harness.to_string());
    let harness = harness.to_string();
    s.ops.spawn(move |out| {
        let result = client.harness_models(&harness, &workspace, fresh).map_err(|e| e.to_string());
        let _ = out.send(crate::r2::Reply::CompareModels { seq, harness, result });
    });
}

pub(crate) fn landed(s: &mut State, seq: u64, harness: &str, result: Result<ModelCatalog, String>) {
    if seq != s.compare.seq { return; }
    s.compare.loading.remove(harness);
    if let Some(picker) = &mut s.picker && matches!(picker.host, PickerHost::Compare(_)) { picker.refreshing = false; }
    let catalog = match result {
        Ok(catalog) => catalog,
        Err(error) => {
            s.compare.error = Some(format!("Could not read {}'s models: {error}", name_of(s, harness)));
            // The run can still start on the agent's own default.
            s.compare.catalogs.get(harness).cloned().unwrap_or_default()
        }
    };
    for run in s.compare.runs.iter_mut().filter(|run| run.harness_id == harness) { runs::settle_run(run, Some(&catalog)); }
    s.compare.catalogs.insert(harness.to_string(), catalog);
}

fn name_of(s: &State, harness: &str) -> String {
    s.harnesses.iter().find(|h| h.id == harness).map_or_else(|| harness.to_string(), |h| h.display_name.clone())
}

/// What the dialog calls each run, as the comparison itself will (`member_labels`).
pub(crate) fn labels(s: &State) -> Vec<String> {
    let members: Vec<_> = s.compare.runs.iter().map(|run| awui_api::RaceMember {
        harness_id: run.harness_id.clone(), model: run.model.clone(), thinking_level: Some(run.thinking_level.clone()).filter(|level| !level.is_empty()), ..Default::default()
    }).collect();
    let names: Vec<String> = s.compare.runs.iter().map(|run| name_of(s, &run.harness_id)).collect();
    awui_view::race::member_labels(&members, &names)
}

/// The request the dialog would send now.
pub fn request(c: &CompareState, workspace: &str) -> CompareRequest {
    CompareRequest { workspace_id: workspace.to_string(), name: c.name.text.trim().to_string(), base: c.base.text.trim().to_string(), prompt: c.prompt.text.clone(), choices: runs::run_choices(&c.runs), extra: Default::default() }
}

/// Whether "Compare" may be pressed: enough runs, a prompt, a base, and a prefix git accepts as a branch word.
pub fn ready(c: &CompareState) -> bool {
    !c.busy && (MIN_COMPARE_RUNS..=MAX_COMPARE_RUNS).contains(&c.runs.len()) && !c.prompt.text.trim().is_empty() && !c.base.text.trim().is_empty() && compare_name_ok(c.name.text.trim())
}

pub fn close(s: &mut State) {
    s.close_pops();
    s.compare.open = false;
    // A list still being read has nowhere to land.
    s.compare.seq += 1;
    s.draft.focused = true;
}

// ------------------------------------------------------------------ a run's picks

fn catalog<'a>(s: &'a State, run: &CompareRun) -> Option<&'a ModelCatalog> { s.compare.catalogs.get(&run.harness_id) }

/// The run an open menu belongs to.
fn at_menu(s: &State) -> Option<usize> { s.compare.menu.map(|(at, _)| at) }

fn pick_agent(s: &mut State, harness: String) {
    let at = at_menu(s);
    shut_menu(s);
    let c = &mut s.compare;
    if let Some(run) = at.and_then(|at| c.runs.get_mut(at)) { runs::pick_agent(run, &harness, &c.catalogs); }
    read_missing(s);
}

pub(crate) fn choose_model(s: &mut State, at: usize, key: &str) {
    let c = &mut s.compare;
    if let Some(run) = c.runs.get_mut(at) {
        let offered = c.catalogs.get(&run.harness_id);
        runs::pick_model(run, key, offered);
    }
}

/// The run's model list, for the shared picker.
pub(crate) fn source(s: &State, at: usize) -> crate::picker_ui::ModelSource {
    let run = s.compare.runs.get(at).cloned().unwrap_or_default();
    let offered = catalog(s, &run).cloned().unwrap_or_default();
    crate::picker_ui::ModelSource {
        models: offered.models.into(),
        current: run.model,
        default_model: offered.default_model.map(|d| d.model),
        prefs: s.model_prefs.get(&run.harness_id).or_else(|| s.start.model_prefs.get(&run.harness_id)).cloned(),
        recents: s.prefs.strings(&format!("recentModels.{}", run.harness_id)),
        harness: run.harness_id,
    }
}

/// A run's effort stops: the model's own default, then its levels.
pub(crate) fn stops(s: &State, at: usize) -> Vec<String> {
    let levels = s.compare.runs.get(at).and_then(|run| Some(crate::picker_ui::levels_of(catalog(s, run)?, run.model.as_deref())));
    std::iter::once(String::new()).chain(levels.unwrap_or_default()).collect()
}

/// The open effort menu's stops, for the shared slider.
pub(crate) fn effort_stops(s: &State) -> Option<usize> {
    s.compare.menu.filter(|(_, menu)| *menu == "effort").map(|(at, _)| stops(s, at).len())
}

fn set_level(s: &mut State, stop: usize) {
    let Some(at) = at_menu(s) else { return };
    let stops = stops(s, at);
    let stop = stop.min(stops.len().max(2) - 1);
    s.compare.effort_stop = stop;
    s.effort_last_stop = stop;
    if let Some(run) = s.compare.runs.get_mut(at) { run.thinking_level = crate::ui::level_at(stop, &stops); }
}

fn toggle_menu(s: &mut State, at: usize, menu: &'static str) {
    let next = (s.compare.menu != Some((at, menu))).then_some((at, menu));
    s.close_pops();
    s.compare.menu = next;
    // The keys go to the open menu, not to the prompt under it.
    s.compare.prompt.focused = next.is_none();
    if next.is_some() && menu == "effort" {
        let level = s.compare.runs.get(at).map(|run| run.thinking_level.clone()).unwrap_or_default();
        s.compare.effort_stop = crate::picker_ui::seat_effort(s, &stops(s, at), &level);
    }
}

fn shut_menu(s: &mut State) { s.compare.menu = None; }

// ------------------------------------------------------------------ drawing

/// Which of the prompt card's three fields has the keys, for the card's ring and a capsule's own.
fn watch(e: El, key: &'static str) -> El {
    e.on_focus_within_change(move |s: &mut State, inside: bool, _tx: &mut rune::Tx| {
        if inside { s.compare.focus = Some(key); } else if s.compare.focus == Some(key) { s.compare.focus = None; }
    })
}

/// The web's `--inset-well`: the page on a dark card, the card itself on a light one.
fn well(t: &Theme) -> rune::Color { if t.light { t.card() } else { t.bg } }

/// A capsule of the composer's row that is typed in (`.compare-chip`): its word, then its value.
fn chip(s: &State, key: &'static str, word: &str, label: &str, edit: &TextEdit, set: fn(&mut State) -> &mut TextEdit, invalid: bool) -> El {
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let h = if phone { 44.0 } else { 32.0 };
    let on = s.compare.focus == Some(key);
    let mut kit = s.kit.clone();
    kit.metrics.field = Some(rune_kit::FieldMetrics { height: h, padding_x: 0.0, ..rune_kit::FieldMetrics::kit(&kit) });
    let input = TextInput::new(edit).plain().text_style(theme::pill_label()).label(label.to_string()).width(None).invalid(invalid).disabled(s.compare.busy).on_edit(move |s: &mut State| set(s)).build(&kit).key(key).grow(1.0).min_w(0.0);
    let face = row().key(format!("{key}-chip")).h(h).px(12.0).gap(6.0).center_y().min_w(0.0).radius(h / 2.0)
        .fill(if on { t.active() } else { t.hover() }).hover(t.active())
        .border(1.0, if invalid { t.danger } else if on { t.accent } else { rune::Color::TRANSPARENT })
        .child(text(word.to_string()).font(theme::pill_label()).color(t.muted).shrink_by(0.0)).child(input);
    watch(if phone { face.grow(1.0).flex_basis(0.0) } else { face.w(180.0) }, key)
}

/// The prompt and where its worktrees start, as one card: the composer's own shape (words, then a row of capsules).
fn prompt_card(s: &State) -> El {
    let t = &s.theme;
    let c = &s.compare;
    let name_bad = !compare_name_ok(c.name.text.trim());
    let prompt = TextArea::new(&c.prompt).label("Prompt").plain().width(None).rows(3).auto_grow(3, 8).max_height(180.0).wrap_anywhere().disabled(c.busy)
        .placeholder("What should the agents do?").on_edit(|s: &mut State| &mut s.compare.prompt).build(&crate::composer_ui::text_kit(s)).key("compare-prompt").px(2.0);
    let card = col().key("compare-card").w_full().px(12.0).py(12.0).gap(8.0).radius(20.0).fill(well(t))
        .border(1.0, if c.focus.is_some() { rune::Color::TRANSPARENT } else { t.hairline() })
        .child(watch(row().w_full().child(prompt.grow(1.0).min_w(0.0)), "compare-prompt"))
        .child(row().w_full().gap(6.0)
            .child(chip(s, "compare-base", "From", "Base branch or commit", &c.base, |s| &mut s.compare.base, c.base.text.trim().is_empty()))
            .child(chip(s, "compare-name", "Prefix", "Task prefix", &c.name, |s| &mut s.compare.name, name_bad)));
    // The composer's focus: one accent ring around the card, whichever of its fields has it.
    if c.focus.is_none() { return card; }
    card.box_shadow(rune::Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 2.0, color: t.accent.alpha(0.55), inset: false })
}

fn notice(t: &Theme, key: String, words: String) -> El {
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .radius(8.0)
        .fill(t.danger.alpha(0.10))
        .border(1.0, t.danger.alpha(0.35))
        .child(text(words).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
}

/// One run: its pickers in the list's columns, and its removal while there are more than two.
fn run_row(s: &State, at: usize, run: &CompareRun, label: &str) -> El {
    let t = &s.theme;
    let c = &s.compare;
    let name = name_of(s, &run.harness_id);
    let offered = catalog(s, run);
    let none = ModelCatalog::default();
    let can = s.harnesses.iter().find(|h| h.id == run.harness_id).map(|h| &h.capabilities);
    let shows = offered.is_some_and(|offered| !offered.models.is_empty());
    let pill = crate::pick_pill::pill(s, crate::pick_pill::Pill {
        keys: CHIPS[at],
        harness: &run.harness_id,
        name: &name,
        label: format!("Agent for run {}: {name}", at + 1),
        catalog: offered.unwrap_or(&none),
        model: run.model.as_deref(),
        level: &run.thinking_level,
        loading: c.loading.contains(&run.harness_id),
        models: can.is_some_and(|can| can.supports_model_selection) && shows,
        levels: can.is_some_and(|can| can.supports_thinking_level) && shows && stops(s, at).len() > 1,
        open: [c.menu == Some((at, "agent")), s.picker.as_ref().is_some_and(|p| p.host == PickerHost::Compare(at)), c.menu == Some((at, "effort"))],
        table: true,
    }, move |s: &mut State, part| {
        if s.compare.busy { return; }
        match part {
            Part::Agent => toggle_menu(s, at, "agent"),
            Part::Model => if s.picker.is_some() { crate::picker_ui::close(s) } else { s.open_model_picker_on(PickerHost::Compare(at), "") },
            Part::Effort => toggle_menu(s, at, "effort"),
        }
    });
    let mut line = row().w_full().gap(8.0).center_y().child(pill);
    if c.runs.len() > MIN_COMPARE_RUNS {
        let id = run.id;
        // The glyph, not its 28 px target, keeps the row's 12 px.
        line = line.child(icon_button(format!("compare-remove-{}", run.id), icons::X, &format!("Remove run {}", at + 1), t.muted, t).mr(-7.0)
            .on_press(move |s: &mut State| if !s.compare.busy { s.close_pops(); runs::remove_run(&mut s.compare.runs, id); }));
    }
    col().key(format!("compare-run-{}", run.id)).role("listitem").label(label.to_string()).w_full()
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
        .child(col().w_full().px(12.0).py(6.0).child(line))
        // Full-bleed: the rule between two rows.
        .child(el().w_full().h(1.0).fill(t.hairline()))
}

/// The list's last row, which adds one (`.compare-add`).
fn add_row(t: &Theme, c: &CompareState) -> El {
    let n = c.runs.len();
    let can = !c.busy && n < MAX_COMPARE_RUNS && n > 0;
    let count = if n >= MAX_COMPARE_RUNS { format!("{MAX_COMPARE_RUNS} runs at most") } else { format!("{n} of {MAX_COMPARE_RUNS}") };
    let ink = if can { t.text_2 } else { t.muted };
    let add = row().key("compare-add").role("button").label("Add a run").focusable(can).disabled(!can).w_full().h(44.0).px(12.0).gap(8.0).center_y()
        .child(crate::ui::icon("glyph", icons::PLUS, 16.0, ink)).child(text("Add a run").font(theme::pill_label()).color(ink)).child(el().grow(1.0))
        .child(text(count).key("compare-count").font(theme::label()).color(t.muted));
    if !can { return add; }
    crate::ripple::on(add.hover(t.hover()).on_press(|s: &mut State| { s.close_pops(); runs::add_run(&mut s.compare.runs); }), "compare-add", 0.0, t.text, 0.14)
}

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let c = &s.compare;
    let workspace = s.session.as_ref().and_then(|x| x.value.get("workspace")).and_then(|w| w.get("name")).and_then(serde_json::Value::as_str)
        .or_else(|| s.start.workspace.as_ref().map(|w| w.name.as_str()))
        .unwrap_or("this project");
    let labels = labels(s);
    // One list with its columns in line, so the runs can be read against each other. Its last row adds one.
    let mut list = col().key("compare-runs").role("list").label("Runs").w_full().growth(GrowthSpec::default());
    for (at, run) in c.runs.iter().enumerate().take(MAX_COMPARE_RUNS) {
        list = list.child(run_row(s, at, run, labels.get(at).map_or("", String::as_str)));
    }
    let list = col().key("compare-list").w_full().radius(12.0).clip_rounded(12.0).fill(well(t)).border(1.0, t.hairline()).child(list).child(add_row(t, c));
    let mut body = col().key("compare-body").w_full().px(18.0).pb(4.0).gap(12.0)
        // The title's own second line (`.dialog-subtitle`), tight under the head.
        .child(text("Each run gets its own worktree and chat. Nothing merges on its own.").font(theme::small()).color(t.muted).wrap().mt(-8.0))
        .child(prompt_card(s))
        .child(list);
    if let Some(error) = &c.error {
        body = body.child(notice(t, "compare-error".into(), error.clone()));
    }
    if !c.failures.is_empty() {
        body = body.child(notice(t, "compare-failures".into(), format!("{}\nThe other runs are going.", c.failures.join("\n"))));
    }
    let n = c.runs.len();
    let go = if c.busy { format!("Starting {n} runs…") } else { format!("Compare {n} runs") };
    let can_go = ready(c);
    let mut go_btn = crate::ui::action(t, "compare-go", &go, SmallTone::Primary, can_go, None);
    if can_go { go_btn = go_btn.on_press(|s: &mut State| s.start_compare()); }
    let away = if c.busy { "Run in the background" } else if c.failures.is_empty() { "Cancel" } else { "Close" };
    let cancel_btn = crate::ui::action(t, "compare-cancel", away, SmallTone::Neutral, true, None).on_press(|s: &mut State| close(s));
    let foot = row().key("compare-actions").w_full().px(18.0).pt(12.0).pb(18.0).gap(8.0).child(el().grow(1.0)).child(cancel_btn).child(go_btn);
    crate::dialog::web_shell_foot(s, "compare", &format!("Compare agents in {workspace}"), 640.0, window, close, body, (foot, 64.0))
}

/// A run's open menu, over the dialog in the dialogs' own layer, as `side_ui::menus` does for its form.
pub(crate) fn menus(s: &State) -> Option<El> {
    let c = &s.compare;
    let picking = s.picker.as_ref().filter(|p| matches!(p.host, PickerHost::Compare(_))).map(|p| p.host);
    if !c.open || (c.menu.is_none() && picking.is_none()) { return None; }
    let t = &s.theme;
    let mut layer = vec![el().key("compare-dismiss").modal_exempt(true).absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.close_pops())];
    if let Some(host) = picking {
        layer.push(crate::picker_ui::model_menu(s, &crate::picker_ui::source_of(s, host), crate::picker_ui::model_popup(host)));
    }
    if let Some((at, menu)) = c.menu && let Some(run) = c.runs.get(at) {
        let [agent, _, effort] = CHIPS[at];
        if menu == "agent" {
            let choices: Vec<_> = s.harnesses.iter().filter(|h| h.enabled != Some(false)).cloned().collect();
            layer.push(crate::start_ui::agent_list(t, agent, "Run with", &choices, &run.harness_id, shut_menu, pick_agent));
        } else {
            layer.push(crate::menus_ui::popup(t, &format!("{effort}-menu"), effort, crate::ui::TRACK_W + 24.0).px(12.0).py(10.0)
                .on_escape(move |s: &mut State, tx: &mut rune::Tx| { shut_menu(s); tx.focus(effort, true); })
                .child(crate::ui::effort_body(s, c.effort_stop, stops(s, at).len(), crate::ui::TRACK_W, &crate::picker_ui::start_level_title(&run.thinking_level), set_level)));
        }
    }
    Some(layer.into_iter().fold(el().key("compare-menus").absolute(0.0, 0.0).size(0.0, 0.0), |held, menu| held.portal(crate::dialog::MODALS, menu)))
}

/// The dialog in use, for a still: the same model on two agents, a third run, and a prompt.
pub(crate) fn scene(s: &mut State) {
    crate::start_ui::scene(s);
    s.open_compare();
    s.compare.prompt = TextEdit::new("Add a dark mode toggle to the settings page and cover it with a test.");
    s.compare.runs.truncate(1);
    runs::add_run(&mut s.compare.runs);
    runs::add_run(&mut s.compare.runs);
    choose_model(s, 0, "cc/claude-sonnet-5.5");
    choose_model(s, 1, "cc/claude-sonnet-5.5");
    s.compare.menu = Some((1, "agent"));
    pick_agent(s, "claude".into());
    s.compare.menu = Some((2, "agent"));
    pick_agent(s, "codex".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        crate::start_ui::scene(&mut s);
        s.open_compare();
        s
    }
    fn settle(rt: &mut rune::Runtime<State>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }
    fn press(rt: &mut rune::Runtime<State>, key: &str) {
        let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn")).rect;
        rt.pointer_down(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        rt.pointer_up(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        settle(rt);
    }
    fn shown(rt: &rune::Runtime<State>, key: &str) -> bool { rt.elements().iter().any(|e| e.key.as_deref() == Some(key)) }

    #[test]
    fn compare_uses_start_workspace_and_matches_web_controls() {
        let mut rt = rune::Runtime::new(compare(), crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        settle(&mut rt);
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Compare agents in awui")), "uses start workspace name when no chat is open");
        let go = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("compare-go")).expect("go button");
        assert!(go.disabled && (go.rect[3] - 34.0).abs() <= 1.0, "compare submit is truly disabled at 34px");
        let cancel = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("compare-cancel")).expect("cancel button");
        assert!(cancel.border_color == Some(rt.state.theme.hairline_strong()) && (cancel.rect[3] - 34.0).abs() <= 1.0, "cancel is bordered 34px .btn");
        assert!(cancel.rect[0] < go.rect[0], "the action comes last, as on the web");
    }

    #[test]
    fn one_model_runs_on_two_agents_and_runs_come_and_go() {
        let mut rt = rune::Runtime::new(compare(), crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
        settle(&mut rt);
        assert_eq!(rt.state.compare.runs.len(), 2);
        assert!(!shown(&rt, "compare-remove-1"), "two runs are the fewest");
        press(&mut rt, "compare-add");
        assert_eq!(rt.state.compare.runs.len(), 3);
        let id = rt.state.compare.runs[0].id;
        press(&mut rt, &format!("compare-remove-{id}"));
        assert_eq!(rt.state.compare.runs.len(), 2);

        // The second run's own picker, then another agent: the model comes along under that agent's id for it.
        rt.update(|s, _| { s.compare.runs[1] = CompareRun { id: 9, harness_id: "pi".into(), ..Default::default() }; });
        settle(&mut rt);
        press(&mut rt, "compare-model-2");
        assert!(rt.state.picker.is_some() && shown(&rt, "compare-model-menu"));
        rt.update(|s, _| crate::picker_ui::choose(s, "cc/claude-sonnet-5.5"));
        settle(&mut rt);
        assert_eq!(rt.state.compare.runs[1].model.as_deref(), Some("cc/claude-sonnet-5.5"));
        press(&mut rt, "compare-agent-2");
        assert!(shown(&rt, "compare-agent-2-menu"));
        press(&mut rt, "compare-agent-2-1");
        assert_eq!((rt.state.compare.runs[1].harness_id.as_str(), rt.state.compare.runs[1].model.as_deref()), ("claude", Some("sonnet")));

        // Escape closes a menu before the dialog.
        press(&mut rt, "compare-effort-2");
        assert!(shown(&rt, "compare-effort-2-menu"));
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() });
        settle(&mut rt);
        assert!(rt.state.compare.menu.is_none() && rt.state.compare.open);
    }

    #[test]
    fn one_run_a_bad_prefix_or_no_prompt_cannot_start() {
        let run = |id| CompareRun { id, harness_id: "pi".into(), ..Default::default() };
        let mut c = CompareState { runs: vec![run(1)], prompt: TextEdit::new("go"), ..Default::default() };
        assert!(!ready(&c));
        c.runs.push(run(2));
        assert!(ready(&c), "the same setup twice is a comparison");
        c.name = TextEdit::new("Bad Name");
        assert!(!ready(&c));
        c.name = TextEdit::new("compare");
        c.prompt = TextEdit::new("  ");
        assert!(!ready(&c));
    }
}
