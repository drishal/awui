//! `src/web/terminal-state.ts` against `awui_view::terminal_state`.
mod common;
use awui_view::terminal_state::{self, TerminalEvent, TerminalPhase, TerminalState};
use common::{arg, check, str};
use serde_json::{json, Value};

fn state(args: &[Value]) -> TerminalState { arg(args, 0) }

fn fold(events: &[Value]) -> TerminalState {
    events
        .iter()
        .fold(terminal_state::initial_terminal_state(), |state, event| {
            terminal_state::reduce_terminal(&state, &serde_json::from_value::<TerminalEvent>(event.clone()).unwrap())
        })
}

fn fold_from(from: TerminalState, events: &[Value]) -> TerminalState {
    events
        .iter()
        .fold(from, |state, event| {
            terminal_state::reduce_terminal(&state, &serde_json::from_value::<TerminalEvent>(event.clone()).unwrap())
        })
}

fn word(phase: TerminalPhase) -> &'static str {
    match phase {
        TerminalPhase::Starting => "starting",
        TerminalPhase::Live => "live",
        TerminalPhase::Exited => "exited",
        TerminalPhase::Closing => "closing",
        TerminalPhase::Failed => "failed",
    }
}

#[test]
fn terminal_state_answers_as_the_web_does() {
    check("terminal-state", |fun, args| {
        Some(match fun {
            "fold" => json!(fold(arg::<Vec<Value>>(args, 0).as_slice())),
            "foldFrom" => json!(fold_from(state(args), arg::<Vec<Value>>(args, 1).as_slice())),
            "terminalStatusLabel" => json!(terminal_state::terminal_status_label(&state(args))),
            "terminalAnnouncement" => json!(terminal_state::terminal_announcement(&state(args))),
            _ => return None,
        })
    });
}

#[test]
fn initial_state_starts_starting() {
    let state = terminal_state::initial_terminal_state();
    assert_eq!(word(state.phase), "starting");
    assert_eq!(state.terminal_id, None);
}

#[test]
fn str_helper_reads_strings() {
    assert_eq!(str(&[json!("x")], 0), "x");
}
