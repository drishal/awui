//! Compare agents (`CompareDialog.tsx`): one prompt, run by two to four harnesses, each in a new worktree with its own
//! chat. A room over a dim like Rename's: which agents (a switch per available harness, the chat's own first and carrying
//! its model), the task prefix, the base branch or commit, the prompt, then "Compare N agents". The server creates only the
//! chosen tasks and reports each one's start failure; the started chats open at once, and the dialog stays only to say
//! what failed. Nothing merges by itself, and a press repeated after a lost answer reuses the request's idempotency key.

use awui_api::{CompareChoice, CompareRequest, compare_name_ok};
use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{TextArea, TextInput};

use crate::theme::{self, Theme};
use crate::ui::{SmallTone, icon, icons};
use crate::State;

/// A harness the dialog can offer: its id, the name a person knows, and whether it can start here.
#[derive(Clone)]
pub struct Agent {
    pub id: String,
    pub name: String,
}

/// What the dialog keeps.
pub struct CompareState {
    pub open: bool,
    /// The available harnesses, read from the server's bootstrap when the dialog opens.
    pub agents: Vec<Agent>,
    /// The chosen harness ids, in the order they were chosen (the chat's own first).
    pub chosen: Vec<String>,
    pub name: TextEdit,
    pub base: TextEdit,
    pub prompt: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// Each agent that could not start, as "<worktree or harness>: <why>".
    pub failures: Vec<String>,
}

impl Default for CompareState {
    fn default() -> Self {
        CompareState { open: false, agents: Vec::new(), chosen: Vec::new(), name: TextEdit::new("compare"), base: TextEdit::new("HEAD"), prompt: TextEdit::new(""), busy: false, error: None, failures: Vec::new() }
    }
}

/// What the worker sends back: the harness list for an opening dialog, or a comparison's started chats and failures.
pub enum Reply {
    Agents(Vec<Agent>),
    Started(Result<(Vec<String>, Vec<String>), String>),
}

/// The harnesses a window with no server offers.
pub fn sample_agents() -> Vec<Agent> {
    [("pi", "Pi"), ("claude", "Claude Code"), ("codex", "Codex"), ("opencode", "OpenCode")].into_iter().map(|(id, name)| Agent { id: id.into(), name: name.into() }).collect()
}

/// The first choices: the chat's own harness, then the other available ones, three at most (the web's default).
pub fn first_choices(agents: &[Agent], own: Option<&str>) -> Vec<String> {
    let mut chosen: Vec<String> = Vec::new();
    if let Some(own) = own.filter(|own| agents.iter().any(|a| a.id == *own)) {
        chosen.push(own.to_string());
    }
    for agent in agents {
        if chosen.len() >= 3 {
            break;
        }
        if !chosen.contains(&agent.id) {
            chosen.push(agent.id.clone());
        }
    }
    chosen
}

/// The request the dialog would send now: the chat's own harness carries the chat's model, the others their defaults.
pub fn request(c: &CompareState, workspace: &str, own: Option<&str>, model: &str) -> CompareRequest {
    let choices = c
        .chosen
        .iter()
        .enumerate()
        .map(|(i, id)| CompareChoice { harness_id: id.clone(), model: (i == 0 && Some(id.as_str()) == own && !model.is_empty()).then(|| model.to_string()), extra: Default::default() })
        .collect();
    CompareRequest { workspace_id: workspace.to_string(), name: c.name.text.trim().to_string(), base: c.base.text.trim().to_string(), prompt: c.prompt.text.clone(), choices, extra: Default::default() }
}

/// Whether "Compare" may be pressed: two to four agents, a prompt, a base, and a prefix git accepts as a branch word.
pub fn ready(c: &CompareState) -> bool {
    !c.busy && (2..=4).contains(&c.chosen.len()) && !c.prompt.text.trim().is_empty() && !c.base.text.trim().is_empty() && compare_name_ok(c.name.text.trim())
}

pub fn close(s: &mut State) {
    s.compare.open = false;
    s.draft.focused = true;
}

fn field(s: &State, key: &str, label: &str, edit: &TextEdit, set: fn(&mut State) -> &mut TextEdit, invalid: bool) -> El {
    let t = &s.theme;
    col()
        .key(format!("compare-{key}-field"))
        .w_full()
        .gap(5.0)
        .child(text(label.to_string()).font(theme::small()).color(t.text_2))
        // The dialog's own field kit and box: the web `.input`'s 34 px well and visible hairline edge.
        .child(crate::ui::dialog_field(s, TextInput::new(edit).label(label.to_string()).width(None).invalid(invalid).on_edit(move |s: &mut State| set(s)).build(&crate::ui::dialog_kit(s)).key(format!("compare-{key}"))))
}

fn harness_checkbox(s: &State, id: String, words: String, on: bool, flip: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    let mark = if on {
        el().size(16.0, 16.0).radius(5.0).fill(t.accent).border(1.0, t.accent).center().child(icon("tick", icons::CHECK, 11.0, t.accent_fg))
    } else {
        el().size(16.0, 16.0).radius(5.0).fill(t.bg).border(1.0, t.hairline_strong())
    };
    row()
        .key(format!("compare-agent-{id}"))
        .role("checkbox")
        .label(words.clone())
        .checked(on)
        .focusable(true)
        .gap(6.0)
        .center_y()
        .radius(5.0)
        .hover(t.hover())
        .on_press(flip)
        .child(mark)
        .child(text(words).font(theme::small()).color(if on { t.text } else { t.text_2 }).truncate())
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

pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let c = &s.compare;
    let workspace = s.session.as_ref().and_then(|x| x.value.get("workspace")).and_then(|w| w.get("name")).and_then(serde_json::Value::as_str)
        .or_else(|| s.start.workspace.as_ref().map(|w| w.name.as_str()))
        .unwrap_or("this project");
    let mut body = col().key("compare-body").w_full().px(18.0).pb(18.0).gap(12.0).child(
        text("Each selected agent gets a new worktree and its own chat. Review and adopt the result later; nothing merges automatically.").font(theme::small()).color(t.muted).wrap(),
    );
    if let Some(error) = &c.error {
        body = body.child(notice(t, "compare-error".into(), error.clone()));
    }
    for (i, failure) in c.failures.iter().enumerate() {
        body = body.child(notice(t, format!("compare-failure-{i}"), failure.clone()));
    }
    // Horizontal flex-wrap checkboxes per available harness; the active one carries its model.
    let own = s.session.as_ref().and_then(|x| x.value.get("harnessId")).and_then(serde_json::Value::as_str).map(str::to_string)
        .or_else(|| (!s.start.harness.is_empty()).then(|| s.start.harness.clone()));
    let own_model = if s.session.is_some() { s.model.clone() } else { s.start.model.clone().unwrap_or_default() };
    let mut checks = row().key("compare-agents-row").w_full().gap(16.0).center_y().flex_wrap();
    for agent in &c.agents {
        let on = c.chosen.contains(&agent.id);
        let id = agent.id.clone();
        let words = if Some(&agent.id) == own.as_ref() && !own_model.is_empty() { format!("{} · {}", agent.name, own_model) } else { agent.name.clone() };
        let flip = move |s: &mut State| {
            if let Some(at) = s.compare.chosen.iter().position(|x| *x == id) {
                s.compare.chosen.remove(at);
            } else {
                s.compare.chosen.push(id.clone());
            }
        };
        checks = checks.child(harness_checkbox(s, agent.id.clone(), words, on, flip));
    }
    let agents = col().key("compare-agents").w_full().gap(8.0)
        .child(text("Run this prompt with").font(theme::small()).color(t.text_2))
        .child(checks);
    let name_bad = !c.name.text.trim().is_empty() && !compare_name_ok(c.name.text.trim());
    body = body
        .child(agents)
        .child(field(s, "name", "Task prefix", &c.name, |s| &mut s.compare.name, name_bad))
        .child(field(s, "base", "Base branch or commit", &c.base, |s| &mut s.compare.base, false))
        .child(
            col().w_full().gap(5.0).child(text("Prompt").font(theme::small()).color(t.text_2)).child(
                // The dialog textarea kit: the web `.compare-prompt`'s chat font over 6 px of padding.
                TextArea::new(&c.prompt).label("Prompt").width(None).rows(7).auto_grow(7, 12).placeholder("What every agent should do").on_edit(|s: &mut State| &mut s.compare.prompt).build(&crate::ui::dialog_kit(s)).key("compare-prompt"),
            ),
        );
    let n = c.chosen.len();
    let go = if c.busy { format!("Creating {n} worktrees…") } else { format!("Compare {n} agents") };
    let can_go = ready(c);
    let mut go_btn = crate::ui::action(t, "compare-go", &go, SmallTone::Primary, can_go, None);
    if can_go { go_btn = go_btn.on_press(|s: &mut State| s.start_compare()); }
    let cancel_btn = crate::ui::action(t, "compare-cancel", if c.busy { "Keep tasks in background" } else { "Cancel" }, SmallTone::Neutral, true, None).on_press(|s: &mut State| close(s));
    let actions = row()
        .key("compare-actions")
        .w_full()
        .pt(4.0)
        .gap(8.0)
        .child(el().grow(1.0))
        .child(go_btn)
        .child(cancel_btn);
    body = body
        .child(actions)
        .child(text("If one agent cannot start, the others keep their worktrees. Its failure appears here; all started chats stay available.").font(theme::label()).color(t.muted).wrap());
    crate::dialog::web_shell(s, "compare", &format!("Compare agents in {workspace}"), 640.0, window, close, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chats_own_harness_comes_first_and_carries_its_model() {
        let agents = sample_agents();
        let mut c = CompareState { chosen: first_choices(&agents, Some("claude")), ..Default::default() };
        assert_eq!(c.chosen, vec!["claude", "pi", "codex"]);
        c.prompt = TextEdit::new("fix the flaky test");
        let r = request(&c, "ws-1", Some("claude"), "opus-4.6");
        assert_eq!(r.choices[0].model.as_deref(), Some("opus-4.6"));
        assert!(r.choices[1..].iter().all(|choice| choice.model.is_none()));
        assert!(ready(&c));
    }

    #[test]
    fn compare_uses_start_workspace_and_matches_web_controls() {
        let mut s = State::new();
        crate::start_ui::scene(&mut s);
        s.open_compare();
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Compare agents in awui")), "uses start workspace name when no chat is open");
        let go = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("compare-go")).expect("go button");
        assert!(go.disabled && (go.rect[3] - 34.0).abs() <= 1.0, "compare submit is truly disabled at 34px");
        let cancel = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("compare-cancel")).expect("cancel button");
        assert!(cancel.border_color == Some(rt.state.theme.hairline_strong()) && (cancel.rect[3] - 34.0).abs() <= 1.0, "cancel is bordered 34px .btn");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("compare-agent-pi") && e.role == "checkbox"));
    }

    #[test]
    fn one_agent_a_bad_prefix_or_no_prompt_cannot_start() {
        let mut c = CompareState { chosen: vec!["pi".into()], prompt: TextEdit::new("go"), ..Default::default() };
        assert!(!ready(&c));
        c.chosen.push("claude".into());
        assert!(ready(&c));
        c.name = TextEdit::new("Bad Name");
        assert!(!ready(&c));
        c.name = TextEdit::new("compare");
        c.prompt = TextEdit::new("  ");
        assert!(!ready(&c));
    }
}
