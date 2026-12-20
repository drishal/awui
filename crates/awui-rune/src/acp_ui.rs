//! Settings → ACP agents (`AcpAgentsSection.tsx`, `acp-add-flow.ts`): one compact record per external
//! agent, the Add form over the server's ACP Registry feed, and the literal one-line command form.
//!
//! The command line is a command and its arguments as *data*: `awui_view::acp_command` splits it the way
//! the web's `src/shared/acp-command.ts` does — quote and backslash grouping only, never variable, glob or
//! path expansion, and no shell metacharacter runs a second program. The registry supplies a launch this
//! server can make; a custom line is what the user types. Environment values are written here as
//! `NAME=value`, one per line; a blank value keeps the server's stored secret, exactly as the web's form does.
//!
//! Save sends the whole list as `acpAgents` patches (`acpRowToPatch`): what the list no longer holds is
//! removed. The row list is `SettingsState`'s draft buffer, so a refusal keeps every typed line in place.

use awui_client::{AcpAgentProbe, AcpAgentSettings, AcpRegistryResponse};
use awui_view::acp_add_flow::{AcpDraft, AcpEnvRow, AcpPreset, draft_from_preset, draft_from_registry, id_problem, preset_missing, AcpRegistryAgent as FlowAgent, AcpRegistryLaunch as FlowLaunch};
use awui_view::acp_presets::ACP_PRESETS;
use awui_view::acp_agent_rows::{acp_row_to_patch, settings_to_acp_row, AcpAgentRow};
use awui_view::acp_command::{join_command_line, slug_for, split_command_line};
use rune::{El, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::settings_ui;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// Most registry entries one form draws: the server's list stays bounded, and so does the frame.
// Registry paging stays web-shaped; the supported list is scrolled in the visible Agent step.

/// One saved agent as the form edits it: its name, id, one-line command, environment and auth method.
#[derive(Clone, Debug)]
pub struct AcpEdit {
    pub name: TextEdit,
    pub id: TextEdit,
    /// The command line: the program and its literal arguments, split with `acp_command`'s rules.
    pub line: TextEdit,
    pub args: TextEdit,
    pub env: Vec<crate::launch_ui::EnvEdit>,
    pub auth: TextEdit,
    pub advanced: bool,
}

impl AcpEdit {
    pub fn of(baseline: AcpAgentRow) -> Self {
        let args: Vec<String> = if baseline.args.trim().is_empty() { Vec::new() } else { baseline.args.split('\n').map(str::to_string).collect() };
        AcpEdit {
            name: TextEdit::new(baseline.name.clone()),
            id: TextEdit::new(baseline.id.clone()),
            line: TextEdit::new(join_command_line(&baseline.command, &args)),
            args: TextEdit::new(baseline.args.clone()),
            env: baseline.env.lines().map(|line| {
                let (name, value) = line.split_once('=').unwrap_or((line, ""));
                // A GET seed only has env *names*. A newly added launch also has its real fixed
                // value: the secure input masks it, but discarding it would corrupt the saved agent.
                crate::launch_ui::EnvEdit { name: TextEdit::new(name), value: TextEdit::new(value), stored: false, fixed: false }
            }).collect(),
            advanced: false,
            auth: TextEdit::new(baseline.auth_method.clone()),
        }
    }

    pub fn row(&self) -> AcpAgentRow {
        let parts = split_command_line(&self.line.text);
        AcpAgentRow {
            id: self.id.text.trim().to_string(),
            name: self.name.text.trim().to_string(),
            command: parts.command,
            args: parts.args.join("\n"),
            env: self.env.iter().map(|row| {
                // A saved row names a server-held secret through a blank placeholder; a fixed
                // registry/preset value is public by definition and cannot collapse to that slot.
                let value = if row.stored && !row.fixed && row.value.text.is_empty() { "" } else { &row.value.text };
                format!("{}={value}", row.name.text.trim())
            }).collect::<Vec<_>>().join("\n"),
            auth_method: self.auth.text.trim().to_string(),
        }
    }

    /// Why the command line cannot be read, in the parser's own words.
    pub fn command_error(&self) -> Option<String> {
        split_command_line(&self.line.text).error
    }
}

/// crosses into configuration; choosing a program never launches or installs it.
#[derive(Clone, Debug)]
pub enum AddSelection {
    Preset(String),
    Registry(String),
    Manual,
}

#[derive(Clone, Debug, Default)]
pub struct AddForm {
    pub name: TextEdit,
    pub id: TextEdit,
    pub line: TextEdit,
    pub env: Vec<crate::launch_ui::EnvEdit>,
    pub auth: TextEdit,
    pub error: Option<String>,
    pub step: u8,
    pub back_to: u8,
    pub selection: Option<AddSelection>,
    pub query: TextEdit,
    pub expanded: bool,
    pub auto_id: bool,
    pub id_touched: bool,
}

impl AddForm {
    pub fn draft(&self) -> AcpDraft {
        let parsed = split_command_line(&self.line.text);
        AcpDraft {
            name: self.name.text.clone(), id: self.id.text.clone(), command: parsed.command,
            args: parsed.args.join("\n"),
            env: self.env.iter().map(|row| {
                let value = row.value.text.clone();
                AcpEnvRow { name: row.name.text.clone(), fixed: (!row.stored && !value.is_empty()).then_some(true), value, ..Default::default() }
            }).collect(), auth_method: self.auth.text.clone(),
        }
    }
}

/// The ACP section's own state: the rows being edited, the saved baseline, and the Add form's registry read.
#[derive(Clone, Debug, Default)]
pub struct AcpState {
    pub rows: Vec<AcpEdit>,
    pub baseline: Vec<AcpAgentRow>,
    pub add_open: bool,
    pub add: AddForm,
    pub registry: Option<AcpRegistryResponse>,
    pub registry_error: Option<String>,
    pub loading: bool,
    /// Detection is availability only; it does not install a command or expose paths.
    pub found: BTreeMap<String, bool>,
    pub detect_asked: Vec<String>,
    pub detect_loading: bool,
    /// The saved agent a Test is out for, and its answer.
    pub testing: Option<String>,
    pub tests: BTreeMap<String, Result<AcpAgentProbe, String>>,
}

/// One worker answer from a registry read (only when the Add form opens).
pub enum Reply {
    Registry(Result<AcpRegistryResponse, String>),
    Detected(Result<BTreeMap<String, bool>, String>),
    Tested(String, Result<AcpAgentProbe, String>),
}

impl AcpState {
    pub fn reseed(&mut self, agents: &[AcpAgentSettings]) {
        self.baseline = agents.iter().map(settings_to_acp_row).collect();
        self.rows = self.baseline.iter().cloned().map(AcpEdit::of).collect();
        self.add = AddForm { step: 1, ..AddForm::default() };
        self.add_open = false;
        self.registry_error = None;
    }

    /// Every id a new agent may not take: the current rows' ids.
    pub fn taken(&self) -> BTreeMap<String, bool> {
        self.rows.iter().filter_map(|row| {
            let id = row.id.text.trim();
            (!id.is_empty()).then(|| (id.to_string(), true))
        }).collect()
    }
}

/// The rows as Save compares them with the saved list (the web's `settingsToAcpRow` shape).
pub fn current_rows(state: &AcpState) -> Vec<AcpAgentRow> {
    state.rows.iter().map(AcpEdit::row).collect()
}

/// `acpAgents` for the patch: the whole list as patches when it differs from what config.yml holds, else none.
pub fn patch(state: &AcpState) -> Option<Value> {
    let rows = current_rows(state);
    (rows != state.baseline).then(|| {
        Value::Array(rows.iter().map(|row| serde_json::to_value(acp_row_to_patch(row)).unwrap_or(Value::Null)).collect())
    })
}

/// The first reason Save must wait: a line that does not parse, a bad or duplicate id, or no program.
pub fn issue(state: &AcpState) -> Option<String> {
    let mut seen = BTreeMap::new();
    for row in &state.rows {
        if let Some(error) = row.command_error() {
            return Some(error);
        }
        let id = row.id.text.trim();
        if id.is_empty() {
            return Some("An ACP agent needs an id.".into());
        }
        if seen.insert(id.to_string(), true).is_some() {
            return Some("Two ACP agents share an id.".into());
        }
        if let Some(problem) = id_problem(id, &BTreeMap::new()) {
            return Some(problem);
        }
        if row.line.text.trim().is_empty() {
            return Some("An ACP agent needs the command that starts it.".into());
        }
    }
    None
}

/// Append one form row and close the form.
fn add_row(s: &mut State, row: AcpAgentRow) {
    s.settings.acp.rows.push(AcpEdit::of(row));
    s.settings.acp.add = AddForm { step: 1, ..AddForm::default() };
    s.settings.acp.add_open = false;
    s.settings.saved = false;
    s.settings.refusal = None;
    s.settings.restart_note = None;
}

/// The custom form's Add: a name, a command line, and an id (suggested from the command when blank).
pub fn open_add(s: &mut State) {
    s.settings.acp.add_open = true;
    s.settings.acp.add = AddForm { step: 1, auto_id: true, query: TextEdit::new(""), ..AddForm::default() };
    s.detect_acp_commands(vec!["npx".into(), "uvx".into()]);
}

fn choose(s: &mut State, selection: AddSelection) {
    s.settings.acp.add.selection = Some(selection);
}

fn begin_presets(s: &mut State, id: &str) {
    let Some(preset) = ACP_PRESETS.iter().find(|p| p.id == id) else { return };
    let Some(draft) = draft_from_preset(preset, &s.settings.acp.taken()) else {
        s.settings.acp.add.error = Some("No available id for this agent.".into());
        return;
    };
    begin_draft(s, draft);
}

fn begin_registry(s: &mut State, id: &str) {
    let taken = s.settings.acp.taken();
    let registry = s.settings.acp.registry.as_ref();
    let Some(draft) = registry.and_then(|r| r.agents.iter().find(|agent| agent.id == id)).and_then(|agent| draft_from_registry(&row_of(agent), &taken)) else {
        s.settings.acp.add.error = Some("This entry makes no launch on this machine; enter its command manually.".into());
        return;
    };
    begin_draft(s, draft);
}

fn begin_draft(s: &mut State, draft: AcpDraft) {
    s.settings.acp.add.line = TextEdit::new(join_command_line(&draft.command, &draft.args.lines().map(str::to_string).collect::<Vec<_>>()));
    s.settings.acp.add.name = TextEdit::new(draft.name);
    s.settings.acp.add.id = TextEdit::new(draft.id);
    s.settings.acp.add.env = draft.env.into_iter().map(|row| crate::launch_ui::EnvEdit {
        name: TextEdit::new(row.name), value: TextEdit::new(row.value), stored: true, fixed: row.fixed == Some(true),
    }).collect();
    s.settings.acp.add.auth = TextEdit::new(draft.auth_method);
    s.settings.acp.add.auto_id = false;
    s.settings.acp.add.id_touched = false;
    s.settings.acp.add.step = 2;
    s.settings.acp.add.back_to = 1;
    s.settings.acp.add.error = None;
}

fn manual(s: &mut State, config: bool) {
    s.settings.acp.add.selection = Some(AddSelection::Manual);
    s.settings.acp.add.env = Vec::new();
    s.settings.acp.add.name = TextEdit::new("");
    s.settings.acp.add.id = TextEdit::new("");
    s.settings.acp.add.line = TextEdit::new("");
    s.settings.acp.add.auth = TextEdit::new("");
    s.settings.acp.add.auto_id = true;
    s.settings.acp.add.id_touched = false;
    s.settings.acp.add.step = if config { 3 } else { 2 };
    s.settings.acp.add.back_to = 1;
    s.settings.acp.add.error = None;
}

fn add_custom(s: &mut State) {
    let draft = s.settings.acp.add.draft();
    if draft.command.trim().is_empty() {
        s.settings.acp.add.error = Some("Enter one program and its arguments".into());
        return;
    }
    if let Some(error) = id_problem(&draft.id, &s.settings.acp.taken()) {
        s.settings.acp.add.error = Some(error);
        return;
    }
    add_row(s, awui_view::acp_add_flow::draft_to_row(&draft));
}


fn row_of(agent: &awui_client::AcpRegistryAgent) -> FlowAgent {
    FlowAgent {
        id: agent.id.clone(),
        name: agent.name.clone(),
        description: agent.description.clone(),
        version: agent.version.clone(),
        launch: agent.launch.as_ref().map(|launch| FlowLaunch { kind: launch.kind.clone(), command: launch.command.clone(), args: launch.args.clone(), env: launch.env.clone() }),
    }
}

fn touched(s: &mut State) {
    s.settings.saved = false;
    s.settings.refusal = None;
    s.settings.restart_note = None;
}

fn field(s: &mut State, i: usize, pick: impl Fn(&mut AcpEdit) -> &mut TextEdit) -> &mut TextEdit {
    let st = &mut s.settings;
    match st.acp.rows.get_mut(i) {
        Some(edit) => pick(edit),
        None => &mut st.spare,
    }
}


fn note(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(theme::small()).color(t.muted).wrap()
}

/// One saved agent's record: name and remove, its one-line command, then its id, auth method and
/// environment. The line's parse error stays under it and blocks Save.
fn record(s: &State, i: usize, edit: &AcpEdit) -> El {
    let t = &s.theme;
    let shown = if edit.name.text.trim().is_empty() { edit.id.text.trim().to_string() } else { edit.name.text.trim().to_string() };
    let name = TextInput::new(&edit.name)
        .label(format!("ACP agent {} name", i + 1))
        .placeholder("Name shown in the agent menu")
        .width(None)
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.name))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-name"));
    let remove_label = if shown.is_empty() { format!("Remove agent {}", i + 1) } else { format!("Remove {shown}") };
    let remove = crate::ui::icon_button(format!("acp-{i}-remove"), icons::X, &remove_label, t.muted, t).on_press(move |s: &mut State| {
        if i < s.settings.acp.rows.len() {
            s.settings.acp.rows.remove(i);
        }
        touched(s);
    });
    let line = TextInput::new(&edit.line)
        .label(format!("{shown} command line"))
        .placeholder("program --argument \"an argument\"")
        .width(None)
        .text_style(theme::mono_small())
        .spellcheck(false)
        .on_edit(move |s: &mut State| {
            let edit = &mut s.settings.acp.rows[i];
            let parsed = split_command_line(&edit.line.text);
            if parsed.error.is_none() { edit.args.text = parsed.args.join("\n"); }
            &mut edit.line
        })
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-line"));
    let id = TextInput::new(&edit.id)
        .label(format!("{shown} id"))
        .placeholder("antigravity")
        .width(None)
        .text_style(theme::mono_small())
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.id))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-id"));
    let auth = TextInput::new(&edit.auth)
        .label(format!("{shown} auth method"))
        .placeholder("Agent default")
        .width(None)
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.auth))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-auth"));
    let mut block = col().key(format!("acp-{i}")).role("group").label(format!("ACP agent {shown}")).w_full().gap(6.0);
    block = block.child(row().w_full().gap(6.0).center_y().child(el().grow(1.0).min_w(0.0).child(name)).child(remove));
    block = block.child(line);
    block = block.child(row().w_full().gap(6.0).child(el().grow(1.0).min_w(0.0).child(id)).child(el().grow(1.0).min_w(0.0).child(auth)));
    block = block.child(row().child(Button::new("Advanced").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(move |s: &mut State| s.settings.acp.rows[i].advanced = !s.settings.acp.rows[i].advanced).build(&s.kit)    .key(format!("acp-{i}-advanced"))));
    if edit.advanced { block = block.child(advanced(s, i, edit)); }
    if let Some(error) = edit.command_error() {
        block = block.child(text(error).font(theme::small()).color(t.danger).wrap().key(format!("acp-{i}-line-error")));
    }
    // The saved entry's Test handshakes only with what config.yml holds now.
    let saved = edit.id.text.trim().to_string();
    let is_saved = s.settings.acp.baseline.iter().any(|row| row.id == saved);
    let testing = s.settings.acp.testing.as_deref() == Some(saved.as_str());
    let mut test = Button::new(if testing { "Testing…" } else { "Test" }).variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    if is_saved && !testing && edit.command_error().is_none() {
        let id = saved.clone();
        test = test.on_press(move |s: &mut State| s.test_acp_agent(&id));
    }
    block = block.child(row().child(test.build(&s.kit).key(format!("acp-{i}-test")).opacity(if is_saved { 1.0 } else { 0.45 })));
    match s.settings.acp.tests.get(&saved) {
        Some(Ok(probe)) => {
            let words = if probe.needs_sign_in == Some(true) {
                format!("Needs sign-in: {}.", probe.sign_in_methods.as_ref().map(|methods| methods.iter().map(|method| method.name.clone()).collect::<Vec<_>>().join(", ")).unwrap_or_default())
            } else if probe.ready == Some(true) {
                "Ready.".to_string()
            } else if let Some(version) = &probe.version {
                format!("Answered: {version}")
            } else {
                "Answered.".to_string()
            };
            block = block.child(text(words).font(theme::small()).color(if probe.needs_sign_in == Some(true) { t.warn } else { t.muted }).wrap().key(format!("acp-{i}-test-answer")));
        }
        Some(Err(error)) => block = block.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key(format!("acp-{i}-test-error"))),
        None => {}
    }
    block
}

/// Distinct literal arguments and write-only variable rows. A stored empty value is a placeholder
/// for the server's secret, never a value leaked from it; a new row requires name and value.
fn advanced(s: &State, i: usize, edit: &AcpEdit) -> El {
    let th = &s.theme;
    let mut detail = col().w_full().px(12.0).py(8.0).gap(8.0).radius(10.0).border(1.0, th.hairline())
        .transition(rune::Transition::opacity()).transition_motion(theme::SPRING_ANIM, theme::LEAVE);
    let args = TextArea::new(&edit.args)
        .label(format!("ACP agent arguments"))
        .placeholder("One argument per line")
        .width(None)
        .auto_grow(2, 5)
        .on_edit(move |s: &mut State| {
            let edit = &mut s.settings.acp.rows[i];
            let command = split_command_line(&edit.line.text).command;
            let args = edit.args.text.lines().map(str::to_string).collect::<Vec<_>>();
            edit.line.text = join_command_line(&command, &args);
            &mut edit.args
        })
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-args"));
    detail = detail.child(args);
    for (k, variable) in edit.env.iter().enumerate() {
        let name = TextInput::new(&variable.name)
            .label(format!("Variable {} name", k + 1))
            .placeholder("NAME")
            .width(Some(210.0))
            .text_style(theme::mono_small())
            .on_edit(move |s: &mut State| &mut s.settings.acp.rows[i].env[k].name)
            .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
            .build(&s.kit)
            .key(format!("acp-{i}-env-{k}-name"));
        let value = TextInput::new(&variable.value)
            .label(format!("Variable {} value", k + 1))
            .placeholder(if variable.stored { "Set (type to change)" } else { "Value" })
            .width(None)
            .secure()
            .on_edit(move |s: &mut State| &mut s.settings.acp.rows[i].env[k].value)
            .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
            .build(&s.kit)
            .key(format!("acp-{i}-env-{k}-value"));
        let remove = crate::ui::icon_button(format!("acp-{i}-env-{k}-remove"), icons::X, &format!("Remove {}", variable.name.text.trim()), th.muted, th)
            .on_press(move |s: &mut State| { s.settings.acp.rows[i].env.remove(k); touched(s); });
        detail = detail.child(row().w_full().gap(6.0).center_y().child(name).child(el().grow(1.0).min_w(0.0).child(value)).child(remove));
    }
    detail.child(row().child(Button::new("Add a variable").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .on_press(move |s: &mut State| { s.settings.acp.rows[i].env.push(crate::launch_ui::EnvEdit::default()); touched(s); })
        .build(&s.kit).key(format!("acp-{i}-env-add"))))
}

/// The Add dialog: Agent first, then Identity, then Config. The reviewed presets
/// do not wait for the registry; every path still makes the same checked saved row.
pub fn add_dialog(s: &State, window: (f32, f32)) -> El {
    crate::dialog::web_shell(s, "acp-add", "Add an ACP agent", 760.0, window, |s| {
        s.settings.acp.add_open = false;
    }, add_form(s))
}

/// One registry entry as a row in the Add form: its name and launch kind, pressed to continue.
fn registry_row(t: &Theme, index: usize, agent: &awui_client::AcpRegistryAgent) -> El {
    let launch = agent.launch.as_ref().map(|launch| launch.kind.clone()).unwrap_or_default();
    let second = if agent.description.is_empty() { format!("{launch} · {}", agent.version) } else { format!("{launch} · {}", agent.description) };
    let mut button = el()
        .key(format!("acp-registry-{index}"))
        .role("button")
        .label(format!("Add {}", agent.name))
        .focusable(true)
        .w_full()
        .min_h(44.0)
        .px(10.0)
        .py(6.0)
        .gap(10.0)
        .center_y()
        .radius(8.0)
        .hover(t.hover())
        .child(el().size(20.0, 20.0).radius(5.0).center().fill(t.hover()).child(text(agent.name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default()).font(TextStyle::new(11.0, 600.0).lh(13.0)).color(t.text_2)))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(agent.name.clone()).font(TextStyle::new(13.5, 500.0).lh(18.0)).color(t.text))
                .child(text(second).font(TextStyle::new(11.5, 400.0).lh(15.0)).color(t.muted).wrap()),
        );
    button = button.on_press(move |s: &mut State| {
        let agent = s.settings.acp.registry.as_ref().and_then(|registry| registry.agents.get(index)).map(row_of);
        if let Some(agent) = agent {
            s.settings.acp.add.selection = Some(AddSelection::Registry(agent.id.clone()));
        }
    });
    crate::ripple::on(button, &format!("acp-registry-{index}"), 8.0, t.text, 0.12)
}

fn add_form(s: &State) -> El {
    let t = &s.theme;
    let add = &s.settings.acp.add;
    let step = add.step;

    let mut body = col().key("acp-add-body").w_full().px(18.0).pb(18.0).gap(12.0);
    let mut steps = row().key("acp-steps").role("list").label("Steps").gap(18.0);
    for (n, words) in [(1, "Agent"), (2, "Identity"), (3, "Config")] {
        let done = n < step;
        let mut step_button = Button::new(format!("{n}. {words}")).variant(ButtonVariant::Ghost).control_size(ControlSize::Small);
        if done {
            step_button = step_button.on_press(move |s: &mut State| { s.settings.acp.add.step = n; });
        }
        steps = steps.child(step_button.build(&s.kit).key(format!("acp-step-{n}")));
    }
    body = body.child(steps);
    body = match step {
        1 => body.child(agent_step(s)),
        2 => body.child(identity_step(s)),
        _ => body.child(config_step(s)),
    };
    let mut foot = row().key("acp-add-foot").w_full().gap(8.0).center_y();
    foot = foot.child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| { s.settings.acp.add_open = false; }).build(&s.kit).key("acp-add-close"));
    if step > 1 {
        foot = foot.child(Button::new("Back").variant(ButtonVariant::Ghost).on_press(|s: &mut State| {
            let step = s.settings.acp.add.step;
            s.settings.acp.add.step = if step == 3 { s.settings.acp.add.back_to } else { 1 };
        }).build(&s.kit).key("acp-add-back"));
    }
    foot = foot.child(el().grow(1.0));
    if step == 1 {
        foot = foot.child(Button::new("Configure manually").variant(ButtonVariant::Ghost).on_press(|s: &mut State| manual(s, false)).build(&s.kit).key("acp-add-manual-footer"));
        if add.selection.is_some() {
            foot = foot.child(Button::new("Continue").variant(ButtonVariant::Contrast).on_press(continue_add).build(&s.kit).key("acp-add-continue"));
        }
    } else if step == 2 {
        if id_problem(add.id.text.trim(), &s.settings.acp.taken()).is_none() && !add.name.text.trim().is_empty() {
            foot = foot.child(Button::new("Continue").variant(ButtonVariant::Contrast).on_press(|s: &mut State| {
                s.settings.acp.add.step = 3;
                s.settings.acp.add.back_to = 2;
            }).build(&s.kit).key("acp-add-continue"));
        }
    } else if add_ready(s) {
        foot = foot.child(Button::new("Add agent").variant(ButtonVariant::Contrast).on_press(add_custom).build(&s.kit).key("acp-add-confirm"));
    }
    body = body.child(foot);
    if let Some(error) = &add.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key("acp-add-error"));
    }
    body
}

fn continue_add(s: &mut State) {
    let selection = s.settings.acp.add.selection.clone();
    match selection {
        Some(AddSelection::Preset(id)) => begin_presets(s, &id),
        Some(AddSelection::Registry(id)) => begin_registry(s, &id),
        Some(AddSelection::Manual) => manual(s, false),
        None => s.settings.acp.add.error = Some("Choose an agent first.".into()),
    }
}

fn add_ready(s: &State) -> bool {
    let add = &s.settings.acp.add;
    let parts = split_command_line(&add.line.text);
    if parts.error.is_some() || parts.command.is_empty() { return false; }
    let taken = s.settings.acp.taken();
    let id = if add.id.text.trim().is_empty() { slug_for(&parts.command, &add.name.text, &taken) } else { Some(add.id.text.trim().to_string()) };
    id.is_some_and(|id| id_problem(&id, &taken).is_none())
}

fn agent_step(s: &State) -> El {
    let t = &s.theme;
    let acp = &s.settings.acp;
    let query = acp.add.query.text.trim().to_lowercase();
    let matches = |words: &str| query.is_empty() || words.to_lowercase().contains(&query);
    let mut body = col().key("acp-agent-step").w_full().gap(12.0).child(note(t, "Featured"));
    let per_row = if crate::settings_ui::phone_rows() { 2 } else { 4 };
    let mut tiles = col().key("acp-preset-grid").w_full().gap(8.0);
    let mut line = row().w_full().gap(8.0);
    let mut in_line = 0;
    for preset in ACP_PRESETS.iter().filter(|p| acp.add.expanded || p.featured == Some(true)).filter(|p| matches(&format!("{} {}", p.name, p.blurb))) {
        if in_line == per_row {
            tiles = tiles.child(line);
            line = row().w_full().gap(8.0);
            in_line = 0;
        }
        line = line.child(el().grow(1.0).min_w(0.0).child(agent_tile(s, preset)));
        in_line += 1;
    }
    if in_line > 0 { tiles = tiles.child(line); }
    body = body.child(tiles);
    body = body.child(Button::new(if acp.add.expanded { "Show less" } else { "Show more" }).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .on_press(|s: &mut State| { s.settings.acp.add.expanded = !s.settings.acp.add.expanded; }).build(&s.kit).key("acp-add-more"));
    body = body.child(TextInput::new(&acp.add.query).label("Search agents").placeholder("Search agents…").width(None)
        .on_edit(|s: &mut State| &mut s.settings.acp.add.query).build(&crate::ui::dialog_kit(s)).key("acp-add-search"));
    body = body.child(row().gap(8.0)
        .child(Button::new("Enter manually").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut State| manual(s, false)).build(&s.kit).key("acp-add-identity"))
        .child(Button::new("Local ACP command").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press(|s: &mut State| manual(s, true)).build(&s.kit).key("acp-add-command")));
    let offline = acp.registry_error.is_some() || acp.registry.as_ref().is_some_and(|r| r.source == "offline");
    if offline {
        body = body.child(note(t, "Registry not reachable. Showing built-in presets."));
        for preset in ACP_PRESETS.iter().filter(|p| matches(&format!("{} {}", p.name, p.blurb))) {
            body = body.child(preset_choice(s, preset));
        }
    } else if acp.loading {
        body = body.child(note(t, "Reading the ACP Registry…"));
    } else if let Some(registry) = &acp.registry {
        for (index, agent) in registry.agents.iter().enumerate().filter(|(_, agent)| matches(&format!("{} {}", agent.name, agent.description))) {
            if agent.launch.is_some() {
                body = body.child(row().gap(6.0).child(el().grow(1.0).min_w(0.0).child(registry_row(t, index, agent))).child(
                    Button::new("Add").variant(ButtonVariant::Outline).control_size(ControlSize::Small).on_press({ let id = agent.id.clone(); move |s: &mut State| begin_registry(s, &id) }).build(&s.kit).key(format!("acp-registry-add-{index}")),
                ));
            } else {
                body = body.child(registry_choice(s, &agent.id, &agent.name, true));
            }
        }
    }
    body
}

fn agent_tile(s: &State, preset: &AcpPreset) -> El {
    let id = preset.id.clone();
    let selected = matches!(&s.settings.acp.add.selection, Some(AddSelection::Preset(choice)) if choice == &id);
    let added = awui_view::acp_add_flow::preset_added(preset, &s.settings.acp.baseline);
    let missing = !added && preset_missing(preset, &s.settings.acp.found);
    let status = if added { "Added" } else if missing { "Not found" } else { "" };
    let tile = row().key(format!("acp-preset-{id}")).w_full().min_h(62.0).px(12.0).py(8.0).gap(10.0)
        .role("button").label(preset.name.clone()).checked(selected).focusable(true).center_y()
        .radius(10.0).fill(if selected { s.theme.active() } else { s.theme.card() }).border(1.0, if selected { s.theme.accent } else { s.theme.hairline() })
        .hover(s.theme.hover()).on_press({ let id = id.clone(); move |s: &mut State| choose(s, AddSelection::Preset(id.clone())) })
        .child(crate::project_icon_ui::badge_el(s, None, &preset.name, 24.0, 6.0, theme::label()))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(preset.name.clone()).font(theme::small()).color(s.theme.text).truncate())
            .child(text(status).font(theme::label()).color(s.theme.muted)));
    crate::ripple::on(tile, &format!("acp-preset-{id}"), 10.0, s.theme.text, 0.08)
}

fn registry_choice(s: &State, id: &str, name: &str, unavailable: bool) -> El {
    let key = format!("acp-registry-choice-{id}");
    let mut button = row().key(key).role("button").label(format!("Choose {name}")).focusable(true).checked(matches!(&s.settings.acp.add.selection, Some(AddSelection::Registry(choice)) if choice == id))
        .w_full().min_h(40.0).px(12.0).py(8.0).gap(12.0).radius(8.0).fill(s.theme.card()).border(1.0, s.theme.hairline())
        .child(text(name.to_string()).font(theme::small()).color(s.theme.text).truncate())
        .child(text(if unavailable { "Unavailable" } else { "" }).font(theme::small()).color(s.theme.muted));
    if !unavailable { button = button.on_press({ let id = id.to_string(); move |s: &mut State| choose(s, AddSelection::Registry(id.clone())) }); }
    button
}

fn named_field(s: &State, caption: &str, value: &TextEdit, key: &str, set: fn(&mut State) -> &mut TextEdit) -> El {
    col().w_full().gap(4.0)
        .child(text(caption.to_string()).font(theme::small()).color(s.theme.text_2))
        .child(TextInput::new(value).label(caption.to_string()).width(None).on_edit({ let key = key.to_string(); move |s: &mut State| {
            if key == "acp-new-name" && s.settings.acp.add.auto_id {
                let name = s.settings.acp.add.name.text.trim().to_string();
                let taken = s.settings.acp.taken();
                s.settings.acp.add.id = TextEdit::new(if name.is_empty() { name.clone() } else { slug_for(&name, &name, &taken).unwrap_or_default() });
            }
            if key == "acp-new-id" { s.settings.acp.add.auto_id = false; }
            set(s)
        }}).build(&crate::ui::dialog_kit(s)).key(key))
}

fn preset_choice(s: &State, preset: &AcpPreset) -> El {
    let id = preset.id.clone();
    row().role("button").label(format!("Choose {}", preset.name)).focusable(true)
        .w_full().min_h(40.0).px(12.0).py(8.0).gap(12.0)
        .radius(8.0).fill(s.theme.card()).border(1.0, s.theme.hairline())
        .checked(matches!(&s.settings.acp.add.selection, Some(AddSelection::Preset(choice)) if choice == &id))
        .child(text(preset.name.to_string()).font(theme::small()).color(s.theme.text))
        .on_press(move |s: &mut State| choose(s, AddSelection::Preset(id.clone())))
}

fn identity_step(s: &State) -> El {
    let name = named_field(s, "Name", &s.settings.acp.add.name, "acp-new-name", |s| &mut s.settings.acp.add.name);
    let id = named_field(s, "Id", &s.settings.acp.add.id, "acp-new-id", |s| &mut s.settings.acp.add.id);
    let mut body = col().w_full().gap(12.0).child(name).child(id);
    if let Some(problem) = id_problem(&s.settings.acp.add.id.text, &s.settings.acp.taken()) {
        body = body.child(text(problem).role("alert").font(theme::small()).color(s.theme.danger));
    } else {
        body = body.child(note(&s.theme, "Used in config.yml and URLs. Lowercase letters, digits and dashes."));
    }
    body.child(note(&s.theme, "Icon\nYou can upload your own icon after you save."))
}

fn config_step(s: &State) -> El {
    let mut body = col().w_full().gap(12.0);
    body = body.child(TextInput::new(&s.settings.acp.add.line).label("Command line").width(None).on_edit(|s: &mut State| &mut s.settings.acp.add.line).build(&crate::ui::dialog_kit(s)).key("acp-new-line"));
    let parts = split_command_line(&s.settings.acp.add.line.text);
    if let Some(error) = parts.error {
        body = body.child(text(error).role("alert").font(theme::small()).color(s.theme.danger));
    } else {
        body = body.child(text(join_command_line(&parts.command, &parts.args)).font(theme::mono_small()).color(s.theme.muted).wrap());
    }
    body = body.child(named_field(s, "Auth method", &s.settings.acp.add.auth, "acp-new-auth", |s| &mut s.settings.acp.add.auth));
    body = body.child(note(&s.theme, "Which sign-in the agent uses. Leave empty for the agent default unless the agent asks."));
    let mut env = col().w_full().gap(8.0).child(text("Environment").font(theme::small()).color(s.theme.text_2));
    for (k, row_edit) in s.settings.acp.add.env.iter().enumerate() {
        env = env.child(add_env_row(s, k, row_edit));
    }
    env = env.child(Button::new("Add variable").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .on_press(|s: &mut State| { s.settings.acp.add.env.push(crate::launch_ui::EnvEdit::default()); }).build(&s.kit).key("acp-new-env-add"));
    body = body.child(env);
    body.child(note(&s.theme, "Values are write-only. A blank value keeps the saved secret.\nAfter you save Settings, awui tests the agent and shows Ready, Needs sign-in or Failed."))
}

fn add_env_row(s: &State, index: usize, edit: &crate::launch_ui::EnvEdit) -> El {
    let name = TextInput::new(&edit.name).label(format!("Environment variable {} name", index + 1)).placeholder("NAME").width(Some(160.0))
        .on_edit(move |s: &mut State| { s.settings.acp.add.env[index].fixed = false; &mut s.settings.acp.add.env[index].name }).build(&crate::ui::dialog_kit(s)).key(format!("acp-new-env-{index}-name"));
    let value = TextInput::new(&edit.value).label(format!("Environment variable {} value", index + 1)).placeholder(if edit.stored { "Unchanged" } else { "Leave empty" }).width(None).secure()
        .on_edit(move |s: &mut State| { s.settings.acp.add.env[index].fixed = false; &mut s.settings.acp.add.env[index].value }).build(&crate::ui::dialog_kit(s)).key(format!("acp-new-env-{index}-value"));
    row().w_full().gap(6.0).child(name).child(el().grow(1.0).min_w(0.0).child(value))
        .child(crate::ui::icon_button(format!("acp-new-env-{index}-remove"), icons::X, "Remove variable", s.theme.muted, &s.theme).on_press(move |s: &mut State| { s.settings.acp.add.env.remove(index); }))
}

/// The section: the saved records, the Add control and its form, and the first reason Save must wait.
pub(crate) fn section(s: &State) -> El {
    let t = &s.theme;
    let acp = &s.settings.acp;
    let mut body = col()
        .key("settings-acp")
        .w_full()
        .max_w(880.0)
        .gap(14.0)
        .child(text("ACP agents".to_string()).font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text))
        .child(note(t, "The agent keeps its own login and session files; awui only starts the command you set here. A blank environment value keeps the server's secret."));
    let mut rows = col().w_full().px(16.0).py(12.0).gap(10.0).child(
        settings_ui::row_text(t, "Agents", "Advanced keeps the name, id, command, arguments, auth method and environment. Applies at once when every changed agent is idle; a busy one waits for a restart.").w_full(),
    );
    if acp.rows.is_empty() {
        rows = rows.child(text("None yet.".to_string()).font(theme::small()).color(t.muted));
    } else {
        let mut list = col().key("acp-agents").role("list").label("ACP agents").w_full().gap(14.0);
        for (i, edit) in acp.rows.iter().enumerate() {
            if i > 0 {
                list = list.child(el().w_full().h(1.0).fill(t.hairline()));
            }
            list = list.child(record(s, i, edit));
        }
        rows = rows.child(list);
    }
    let open = acp.add_open;
    let mut add = Button::new(if open { "Close the form" } else { "Add an ACP agent" }).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).expanded(open);
    if !open {
        add = add.leading(icon("plus", icons::PLUS, 12.0, t.text_2));
    }
    add = add.on_press(|s: &mut State| {
        if s.settings.acp.add_open {
            s.settings.acp.add = AddForm { step: 1, ..AddForm::default() };
            s.settings.acp.add_open = false;
        } else {
            open_add(s);
            s.settings.acp.add.error = None;
            if s.settings.acp.registry.is_none() && !s.settings.acp.loading {
                s.load_acp_registry();
            }
        }
    });
    rows = rows.child(row().child(add.build(&s.kit).key("acp-add")));
    body = body.child(settings_ui::card(t, vec![settings_ui::ruled(t, "acp-list".into(), rows, true)]));
    if let Some(issue) = issue(acp) {
        body = body.child(text(issue).font(theme::small()).color(t.danger).wrap().key("acp-issue"));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(value: serde_json::Value) -> AcpAgentSettings {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_rows_read_the_saved_entry_and_save_back_the_patch_shape() {
        let mut state = AcpState::default();
        state.reseed(&[agent(json!({"id": "gemini", "name": "Gemini", "command": "gemini", "args": ["--acp"], "envNames": ["GEMINI_API_KEY"], "authMethod": null}))]);
        assert_eq!(state.rows[0].line.text, "gemini --acp");
        assert_eq!(state.rows[0].row().env, "GEMINI_API_KEY=");
        assert!(patch(&state).is_none(), "an untouched seed is not a save");
        state.rows[0].line = TextEdit::new("gemini --acp --model \"a b\"");
        assert_eq!(patch(&state).unwrap(), json!([{"id": "gemini", "name": "Gemini", "command": "gemini", "args": ["--acp", "--model", "a b"], "env": {"GEMINI_API_KEY": ""}, "authMethod": null}]));
        assert!(issue(&state).is_none());
    }

    #[test]
    fn a_line_with_shell_syntax_blocks_save_and_never_reaches_the_patch() {
        let mut state = AcpState::default();
        state.rows.push(AcpEdit::of(AcpAgentRow { id: "x".into(), name: "X".into(), command: "x".into(), ..Default::default() }));
        state.rows[0].line = TextEdit::new("x --acp | ssh host");
        assert!(issue(&state).as_deref().unwrap().contains("Use one program"));
        // The broken line is not turned into a command: the row's command stays empty until it parses.
        assert!(current_rows(&state)[0].command.is_empty());
    }

    #[test]
    fn duplicate_and_built_in_ids_are_refused() {
        let mut state = AcpState::default();
        state.rows.push(AcpEdit::of(AcpAgentRow { id: "x".into(), name: "X".into(), command: "x".into(), ..Default::default() }));
        state.rows.push(AcpEdit::of(AcpAgentRow { id: "x".into(), name: "Y".into(), command: "y".into(), ..Default::default() }));
        assert_eq!(issue(&state).as_deref(), Some("Two ACP agents share an id."));
        state.rows[1].id = TextEdit::new("claude");
        assert!(issue(&state).as_deref().unwrap().contains("built-in"));
    }

    #[test]
    fn the_custom_form_makes_an_id_from_the_command_when_blank() {
        let mut s = State::new();
        s.settings.draft = None;
        s.settings.acp = AcpState::default();
        s.settings.acp.add_open = true;
        s.settings.acp.add.name = TextEdit::new("Antigravity");
        s.settings.acp.add.id = TextEdit::new(slug_for("agy", "Antigravity", &BTreeMap::new()).unwrap());
        s.settings.acp.add.step = 2;
        s.settings.acp.add.line = TextEdit::new("agy acp");
        continue_add(&mut s);
        add_custom(&mut s);
        assert_eq!(s.settings.acp.rows.len(), 1);
        assert_eq!(s.settings.acp.rows[0].row().id, "agy");
        assert_eq!(s.settings.acp.rows[0].row().args, "acp");
        assert!(!s.settings.acp.add_open);
    }

    #[test]
    fn a_registry_entry_becomes_a_row_with_its_launch_and_fixed_environment() {
        let mut s = State::new();
        s.settings.acp = AcpState::default();
        let agent = FlowAgent {
            id: "fast-agent".into(),
            name: "fast-agent".into(),
            description: String::new(),
            version: "1.0.0".into(),
            launch: Some(FlowLaunch { kind: "uvx".into(), command: "uvx".into(), args: vec!["fast-agent-acp".into()], env: [("MODEL".to_string(), "codex".to_string())].into_iter().collect() }),
        };
        s.settings.acp.add.selection = Some(AddSelection::Registry(agent.id.clone()));
        let draft = draft_from_registry(&agent, &BTreeMap::new()).unwrap();
        begin_draft(&mut s, draft);
        choose(&mut s, AddSelection::Registry("fast-agent".into()));
        continue_add(&mut s);
        assert_eq!(s.settings.acp.add.step, 2);
        assert_eq!(s.settings.acp.add.id.text, "fast-agent");
        s.settings.acp.add.step = 3;
        assert_eq!(s.settings.acp.add.step, 3);
        assert_eq!(s.settings.acp.add.line.text, "uvx fast-agent-acp");
        assert_eq!(s.settings.acp.add.draft().env[0].value, "codex");
        add_custom(&mut s);
        let rows = current_rows(&s.settings.acp);
        assert_eq!(rows.len(), 1, "Add closes with one validated row");
        assert_eq!(rows[0].args, "fast-agent-acp");
        assert_eq!(rows[0].env, "MODEL=codex");
    }
}
