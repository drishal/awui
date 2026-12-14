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
use awui_view::acp_add_flow::{draft_from_registry, draft_to_row, id_problem, AcpRegistryAgent as FlowAgent, AcpRegistryLaunch as FlowLaunch};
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

const ROW_H: f32 = 64.0;
/// Most registry entries one form draws: the server's list stays bounded, and so does the frame.
const REGISTRY_SHOWN: usize = 24;

/// One saved agent as the form edits it: its baseline row (what Save compares against) and the fields.
#[derive(Clone, Debug)]
pub struct AcpEdit {
    pub baseline: AcpAgentRow,
    pub name: TextEdit,
    pub id: TextEdit,
    /// The command line: the program and its literal arguments, split with `acp_command`'s rules.
    pub line: TextEdit,
    pub env: TextEdit,
    pub auth: TextEdit,
}

impl AcpEdit {
    pub fn of(baseline: AcpAgentRow) -> Self {
        let args: Vec<String> = if baseline.args.trim().is_empty() { Vec::new() } else { baseline.args.split('\n').map(str::to_string).collect() };
        AcpEdit {
            name: TextEdit::new(baseline.name.clone()),
            id: TextEdit::new(baseline.id.clone()),
            line: TextEdit::new(join_command_line(&baseline.command, &args)),
            env: TextEdit::new(baseline.env.clone()),
            auth: TextEdit::new(baseline.auth_method.clone()),
            baseline,
        }
    }

    pub fn row(&self) -> AcpAgentRow {
        let parts = split_command_line(&self.line.text);
        AcpAgentRow {
            id: self.id.text.trim().to_string(),
            name: self.name.text.trim().to_string(),
            command: parts.command,
            args: parts.args.join("\n"),
            env: self.env.text.trim().to_string(),
            auth_method: self.auth.text.trim().to_string(),
        }
    }

    /// Why the command line cannot be read, in the parser's own words.
    pub fn command_error(&self) -> Option<String> {
        split_command_line(&self.line.text).error
    }
}

/// The Add form: the registry can fill it, or the person types a command.
#[derive(Clone, Debug, Default)]
pub struct AddForm {
    pub name: TextEdit,
    pub id: TextEdit,
    pub line: TextEdit,
    pub env: TextEdit,
    pub auth: TextEdit,
    pub error: Option<String>,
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
    /// The saved agent a Test is out for, and its answer.
    pub testing: Option<String>,
    pub tests: BTreeMap<String, Result<AcpAgentProbe, String>>,
}

/// One worker answer from a registry read (only when the Add form opens).
pub enum Reply {
    Registry(Result<AcpRegistryResponse, String>),
    Tested(String, Result<AcpAgentProbe, String>),
}

impl AcpState {
    pub fn reseed(&mut self, agents: &[AcpAgentSettings]) {
        self.baseline = agents.iter().map(settings_to_acp_row).collect();
        self.rows = self.baseline.iter().cloned().map(AcpEdit::of).collect();
        self.add = AddForm::default();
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
    s.settings.acp.add = AddForm::default();
    s.settings.acp.add_open = false;
    s.settings.saved = false;
    s.settings.refusal = None;
    s.settings.restart_note = None;
}

/// The custom form's Add: a name, a command line, and an id (suggested from the command when blank).
fn add_custom(s: &mut State) {
    let taken = s.settings.acp.taken();
    let form = &s.settings.acp.add;
    let name = form.name.text.trim().to_string();
    let parts = split_command_line(&form.line.text);
    let Some(error) = parts.error.clone().or_else(|| (parts.command.is_empty()).then(|| "Enter one program and its arguments".to_string())) else {
        let id = if form.id.text.trim().is_empty() {
            match slug_for(&parts.command, &name, &taken) {
                Some(id) => id,
                None => {
                    s.settings.acp.add.error = Some("No available id for this agent.".into());
                    return;
                }
            }
        } else {
            form.id.text.trim().to_string()
        };
        if let Some(problem) = id_problem(&id, &taken) {
            s.settings.acp.add.error = Some(problem);
            return;
        }
        let row = AcpAgentRow {
            id,
            name,
            command: parts.command,
            args: parts.args.join("\n"),
            env: form.env.text.trim().to_string(),
            auth_method: form.auth.text.trim().to_string(),
        };
        add_row(s, row);
        return;
    };
    s.settings.acp.add.error = Some(error);
}

/// The registry's Add: the entry's launch as a draft row, with the free id the flow picks.
fn add_registry(s: &mut State, agent: &FlowAgent) {
    let taken = s.settings.acp.taken();
    let Some(row) = draft_from_registry(agent, &taken).map(|draft| draft_to_row(&draft)) else {
        s.settings.acp.add.error = Some("This entry makes no launch on this machine; enter its command manually.".into());
        return;
    };
    add_row(s, row);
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

fn hint(t: &Theme, words: String) -> El {
    text(words).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).wrap()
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
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.line))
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
    let env = TextArea::new(&edit.env)
        .label(format!("{shown} environment"))
        .placeholder("NAME=value per line; a blank value keeps the stored secret")
        .width(None)
        .auto_grow(2, 6)

        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.env))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("acp-{i}-env"));
    let mut block = col().key(format!("acp-{i}")).role("group").label(format!("ACP agent {shown}")).w_full().gap(6.0);
    block = block.child(row().w_full().gap(6.0).center_y().child(el().grow(1.0).min_w(0.0).child(name)).child(remove));
    block = block.child(line);
    block = block.child(row().w_full().gap(6.0).child(el().grow(1.0).min_w(0.0).child(id)).child(el().grow(1.0).min_w(0.0).child(auth)));
    block = block.child(env);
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

/// One registry entry as a row in the Add form: its name and launch kind, pressed to add its launch.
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
            add_registry(s, &agent);
        }
    });
    crate::ripple::on(button, &format!("acp-registry-{index}"), 8.0, t.text, 0.12)
}

/// The Add form: the registry's entries that make a launch here, then the custom command line.
fn add_form(s: &State) -> El {
    let t = &s.theme;
    let acp = &s.settings.acp;
    let mut body = col().key("acp-add").role("group").label("Add an ACP agent").w_full().gap(8.0);
    if acp.loading {
        body = body.child(note(t, "Reading the ACP Registry…"));
    } else if let Some(error) = &acp.registry_error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.warn).wrap());
    }
    if let Some(registry) = &acp.registry {
        let launched: Vec<&awui_client::AcpRegistryAgent> = registry.agents.iter().filter(|agent| agent.launch.is_some()).collect();
        if !launched.is_empty() {
            body = body.child(note(t, "From the ACP Registry (reviewed entries; awui only starts the command it names):"));
            let mut list = col().key("acp-registry-list").role("list").label("ACP Registry agents").w_full().gap(2.0);
            for (index, agent) in launched.iter().take(REGISTRY_SHOWN).enumerate() {
                list = list.child(registry_row(t, index, agent));
            }
            body = body.child(list);
            if launched.len() > REGISTRY_SHOWN {
                body = body.child(note(t, &format!("…and {} more; enter one below.", launched.len() - REGISTRY_SHOWN)));
            }
        } else {
            body = body.child(note(t, "The registry lists no agent this machine can launch; enter one below."));
        }
        if registry.source == "offline" {
            body = body.child(note(t, "The registry could not be reached; the form below still works."));
        }
    }
    body = body.child(note(t, "Or enter the program and its arguments. Quotes group one argument; nothing is expanded."));
    let add = &s.settings.acp.add;
    let name = TextInput::new(&add.name)
        .label("New ACP agent name")
        .placeholder("Antigravity")
        .width(None)
        .on_edit(|s: &mut State| &mut s.settings.acp.add.name)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| s.settings.acp.add.error = None)
        .build(&s.kit)
        .key("acp-new-name");
    let id = TextInput::new(&add.id)
        .label("New ACP agent id")
        .placeholder("antigravity (made from the command when empty)")
        .width(None)
        .text_style(theme::mono_small())
        .on_edit(|s: &mut State| &mut s.settings.acp.add.id)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| s.settings.acp.add.error = None)
        .build(&s.kit)
        .key("acp-new-id");
    let line = TextInput::new(&add.line)
        .label("New ACP agent command line")
        .placeholder("agy acp")
        .width(None)
        .text_style(theme::mono_small())
        .spellcheck(false)
        .on_edit(|s: &mut State| &mut s.settings.acp.add.line)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| s.settings.acp.add.error = None)
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| add_custom(s))
        .build(&s.kit)
        .key("acp-new-line");
    let env = TextArea::new(&add.env)
        .label("New ACP agent environment")
        .placeholder("NAME=value per line")
        .width(None)
        .auto_grow(2, 5)

        .on_edit(|s: &mut State| &mut s.settings.acp.add.env)
        .build(&s.kit)
        .key("acp-new-env");
    let ready = !add.line.text.trim().is_empty();
    let mut add_button = Button::new("Add agent").variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    if ready {
        add_button = add_button.on_press(|s: &mut State| add_custom(s));
    }
    let mut cancel = Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small);
    cancel = cancel.on_press(|s: &mut State| {
        s.settings.acp.add = AddForm::default();
        s.settings.acp.add_open = false;
    });
    body = body
        .child(row().w_full().gap(6.0).child(el().grow(1.0).min_w(0.0).child(name)).child(el().grow(1.0).min_w(0.0).child(id)))
        .child(line)
        .child(env)
        .child(row().gap(6.0).child(add_button.build(&s.kit).key("acp-add-confirm").opacity(if ready { 1.0 } else { 0.45 })).child(cancel.build(&s.kit).key("acp-add-cancel")));
    if let Some(error) = &add.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap().key("acp-add-error"));
    }
    body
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
    let mut add = Button::new(if acp.add_open { "Close the form" } else { "Add an ACP agent" }).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).leading(icon("plus", icons::PLUS, 12.0, t.text_2));
    add = add.on_press(|s: &mut State| {
        if s.settings.acp.add_open {
            s.settings.acp.add = AddForm::default();
            s.settings.acp.add_open = false;
        } else {
            s.settings.acp.add_open = true;
            s.settings.acp.add.error = None;
            if s.settings.acp.registry.is_none() && !s.settings.acp.loading {
                s.load_acp_registry();
            }
        }
    });
    rows = rows.child(row().child(add.build(&s.kit).key("acp-add")));
    if acp.add_open {
        rows = rows.child(add_form(s));
    }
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
        assert_eq!(state.rows[0].env.text, "GEMINI_API_KEY=");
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
        s.settings.acp.add.line = TextEdit::new("agy acp");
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
        add_registry(&mut s, &agent);
        assert_eq!(s.settings.acp.rows[0].row().id, "fast-agent");
        assert_eq!(s.settings.acp.rows[0].line.text, "uvx fast-agent-acp");
        assert_eq!(s.settings.acp.rows[0].env.text, "MODEL=codex");
    }
}
