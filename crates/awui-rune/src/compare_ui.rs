//! Compare agents (`CompareDialog.tsx`): one prompt, run by two to four harnesses, each in a new worktree with its own
//! chat. A room over a dim like Rename's: which agents (a switch per available harness, the chat's own first and carrying
//! its model), the task prefix, the base branch or commit, the prompt, then "Compare N agents". The server creates only the
//! chosen tasks and reports each one's start failure; the started chats open at once, and the dialog stays only to say
//! what failed. Nothing merges by itself, and a press repeated after a lost answer reuses the request's idempotency key.

use awui_api::{CompareChoice, CompareRequest, compare_name_ok};
use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextArea, TextInput};

use crate::theme::{self, Theme};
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
        .gap(4.0)
        .child(text(label.to_string()).font(theme::label()).color(t.muted))
        .child(TextInput::new(edit).label(label.to_string()).width(None).invalid(invalid).on_edit(move |s: &mut State| set(s)).build(&s.kit).key(format!("compare-{key}")))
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
    let mut body = col().key("compare-body").w_full().px(20.0).pb(16.0).gap(12.0).child(
        text("Each selected agent gets a new worktree and its own chat. Review and adopt the result later; nothing merges automatically.").font(theme::small()).color(t.muted).wrap(),
    );
    if let Some(error) = &c.error {
        body = body.child(notice(t, "compare-error".into(), error.clone()));
    }
    for (i, failure) in c.failures.iter().enumerate() {
        body = body.child(notice(t, format!("compare-failure-{i}"), failure.clone()));
    }
    // One switch per available harness; the chat's own carries its model so the comparison starts from what is running.
    let own = s.session.as_ref().and_then(|x| x.value.get("harnessId")).and_then(serde_json::Value::as_str).map(str::to_string);
    let mut agents = col().key("compare-agents").w_full().gap(6.0).child(text("Run this prompt with").font(theme::label()).color(t.muted));
    for agent in &c.agents {
        let on = c.chosen.contains(&agent.id);
        let id = agent.id.clone();
        let words = if Some(&agent.id) == own.as_ref() && !s.model.is_empty() { format!("{} · {}", agent.name, s.model) } else { agent.name.clone() };
        let flip = move |s: &mut State| {
            if let Some(at) = s.compare.chosen.iter().position(|x| *x == id) {
                s.compare.chosen.remove(at);
            } else {
                s.compare.chosen.push(id.clone());
            }
        };
        agents = agents.child(
            row()
                .key(format!("compare-agent-{}", agent.id))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(crate::controls::switch(s, format!("compare-switch-{}", agent.id), on, &agent.name, flip.clone()))
                .child(text(words).font(theme::small()).color(if on { t.text } else { t.text_2 }).truncate().grow(1.0).min_w(0.0).on_press(flip)),
        );
    }
    let name_bad = !c.name.text.trim().is_empty() && !compare_name_ok(c.name.text.trim());
    body = body
        .child(agents)
        .child(row().w_full().gap(12.0).child(el().grow(1.0).min_w(0.0).child(field(s, "name", "Task prefix", &c.name, |s| &mut s.compare.name, name_bad))).child(el().grow(1.0).min_w(0.0).child(field(s, "base", "Base branch or commit", &c.base, |s| &mut s.compare.base, false))))
        .child(
            col().w_full().gap(4.0).child(text("Prompt").font(theme::label()).color(t.muted)).child(
                TextArea::new(&c.prompt).label("Prompt").width(None).auto_grow(5, 12).placeholder("What every agent should do").on_edit(|s: &mut State| &mut s.compare.prompt).build(&s.kit).key("compare-prompt"),
            ),
        )
        .child(text("If one agent cannot start, the others keep their worktrees. Its failure appears here; all started chats stay available.").font(theme::label()).color(t.muted).wrap());
    let n = c.chosen.len();
    let go = if c.busy { format!("Creating {n} worktrees…") } else { format!("Compare {n} agents") };
    let actions = row()
        .key("compare-actions")
        .w_full()
        .px(20.0)
        .pb(18.0)
        .gap(8.0)
        .child(el().grow(1.0))
        .child(crate::ripple::on(
            // While it runs, closing leaves the tasks going in the background; nothing is cancelled.
            Button::new(if c.busy { "Keep tasks in background" } else { "Cancel" }).variant(ButtonVariant::Ghost).on_press(|s: &mut State| close(s)).build(&s.kit).key("compare-cancel"),
            "compare-cancel",
            8.0,
            t.text,
            0.12,
        ))
        .child(crate::ripple::on(
            Button::new(go).variant(ButtonVariant::Contrast).on_press(|s: &mut State| s.start_compare()).build(&s.kit).key("compare-go").opacity(if ready(c) || c.busy { 1.0 } else { 0.45 }),
            "compare-go",
            8.0,
            t.inverse_fg,
            0.20,
        ));
    let workspace = s.session.as_ref().and_then(|x| x.value.get("workspace")).and_then(|w| w.get("name")).and_then(serde_json::Value::as_str).unwrap_or("this project");
    let room = col()
        .key("compare-room")
        .w((window.0 - 64.0).clamp(320.0, 560.0))
        .max_h(window.1 - 64.0)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(t.card())
        .border(1.0, t.hairline())
        .shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far())
        .on_press(|_s: &mut State| {})
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| close(s))
        .transition(Transition::scale(0.98).combined(Transition::opacity()))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(row().key("compare-head").w_full().h(52.0).px(20.0).center_y().child(text(format!("Compare agents in {workspace}")).font(theme::title()).color(t.text).truncate()))
        // The body scrolls inside whatever the window leaves after the head and the actions, so a long prompt never pushes
        // the buttons off screen; it is as tall as its content until then.
        .child(col().key("compare-scroll").w_full().max_h((window.1 - 64.0 - 52.0 - 70.0).max(160.0)).scroll(rune::ScrollSpec { stick_bottom: false }).child(body))
        .child(actions);
    col()
        .key("compare-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.40))
        .backdrop_blur(6.0)
        .on_press(|s: &mut State| close(s))
        .child(room)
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
