//! The terminal panel's pure state (`src/web/terminal-state.ts`, ported): which phase the session is in,
//! its id, and how it ended. The terminal frame owns the output itself; this only tracks what the header,
//! the announcements, and the close flow need.

use serde::{Deserialize, Serialize};

/// The session's phase (`TerminalPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalPhase { Starting, Live, Exited, Closing, Failed }

/// The state the header, the announcements, and the close flow read (`TerminalState`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalState {
    pub phase: TerminalPhase,
    /// The server terminal's id, `None` until the create route answered.
    pub terminal_id: Option<String>,
    pub exit: Option<TerminalExit>,
    pub error: Option<String>,
}

/// How the shell ended (`exit`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExit {
    pub code: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i64>,
}

/// An event the terminal panel folds (`TerminalEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TerminalEvent {
    Created { id: String },
    Output,
    Exit { code: i64, #[serde(default, skip_serializing_if = "Option::is_none")] signal: Option<i64> },
    Fail { error: String },
    Closing,
}

/// The state before any event (`initialTerminalState`).
pub fn initial_terminal_state() -> TerminalState {
    TerminalState { phase: TerminalPhase::Starting, terminal_id: None, exit: None, error: None }
}

/// Fold one event (`reduceTerminal`). Closing is sticky: the panel is on its way out, an exit
/// mid-delete must not flip it back to a live-looking "exited" state.
pub fn reduce_terminal(state: &TerminalState, event: &TerminalEvent) -> TerminalState {
    match event {
        TerminalEvent::Created { id } => TerminalState { terminal_id: Some(id.clone()), ..state.clone() },
        TerminalEvent::Output => {
            if state.phase == TerminalPhase::Starting {
                TerminalState { phase: TerminalPhase::Live, ..state.clone() }
            } else {
                state.clone()
            }
        }
        TerminalEvent::Exit { code, signal } => {
            let exit = Some(TerminalExit { code: *code, signal: *signal });
            // Closing is sticky: the panel is on its way out, an exit mid-delete
            // must not flip it back to a live-looking "exited" state.
            let phase = if state.phase == TerminalPhase::Closing { TerminalPhase::Closing } else { TerminalPhase::Exited };
            TerminalState { exit, phase, ..state.clone() }
        }
        TerminalEvent::Fail { error } => TerminalState { phase: TerminalPhase::Failed, error: Some(error.clone()), ..state.clone() },
        TerminalEvent::Closing => TerminalState { phase: TerminalPhase::Closing, ..state.clone() },
    }
}

/// The header's one-word status (`terminalStatusLabel`).
pub fn terminal_status_label(state: &TerminalState) -> &'static str {
    match state.phase {
        TerminalPhase::Starting => "starting",
        TerminalPhase::Live => "live",
        TerminalPhase::Exited => "exited",
        TerminalPhase::Closing => "closing",
        TerminalPhase::Failed => "failed",
    }
}

/// What a screen reader announces when the phase changes (`terminalAnnouncement`).
pub fn terminal_announcement(state: &TerminalState) -> String {
    match state.phase {
        TerminalPhase::Starting => "Terminal starting".into(),
        TerminalPhase::Live => "Terminal ready".into(),
        TerminalPhase::Exited => match &state.exit {
            None => "Terminal exited".into(),
            Some(exit) => match exit.signal {
                None => format!("Terminal exited with code {}", exit.code),
                Some(signal) => format!("Terminal exited with code {} (signal {})", exit.code, signal),
            },
        },
        TerminalPhase::Closing => "Terminal closing".into(),
        // `state.error || "unknown error"`: an empty error is unknown, like JavaScript's `||`.
        TerminalPhase::Failed => {
            let error = state.error.as_deref().filter(|error| !error.is_empty()).unwrap_or("unknown error");
            format!("Terminal failed: {error}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(value: serde_json::Value) -> TerminalEvent { serde_json::from_value(value).unwrap() }
    fn fold(state: &TerminalState, events: &[serde_json::Value]) -> TerminalState {
        events.iter().fold(state.clone(), |state, e| reduce_terminal(&state, &event(e.clone())))
    }

    #[test]
    fn starts_in_the_starting_phase_with_no_terminal_and_no_exit() {
        let state = initial_terminal_state();
        assert_eq!(state.phase, TerminalPhase::Starting);
        assert_eq!(state.terminal_id, None);
        assert_eq!(state.exit, None);
        assert_eq!(state.error, None);
    }

    #[test]
    fn records_the_server_terminal_s_id_and_keeps_the_starting_phase() {
        let state = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"})]);
        assert_eq!(state.terminal_id.as_deref(), Some("t1"));
        assert_eq!(state.phase, TerminalPhase::Starting);
        assert_eq!(state.exit, None);
        assert_eq!(state.error, None);
    }

    #[test]
    fn flips_starting_to_live_on_the_first_output() {
        let state = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "output"})]);
        assert_eq!(state.phase, TerminalPhase::Live);
    }

    #[test]
    fn stays_live_on_later_output() {
        let state = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "output"}), json!({"type": "output"})]);
        assert_eq!(state.phase, TerminalPhase::Live);
    }

    #[test]
    fn does_not_resurrect_a_failed_or_closing_session() {
        let failed = fold(&initial_terminal_state(), &[json!({"type": "fail", "error": "gone"}), json!({"type": "output"})]);
        assert_eq!(failed.phase, TerminalPhase::Failed);
        let closing = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "closing"}), json!({"type": "output"})]);
        assert_eq!(closing.phase, TerminalPhase::Closing);
    }

    #[test]
    fn marks_the_session_exited_with_its_code_and_keeps_the_signal() {
        let state = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "exit", "code": 0})]);
        assert_eq!(state.phase, TerminalPhase::Exited);
        assert_eq!(state.exit.as_ref().unwrap().code, 0);
        assert_eq!(state.exit.as_ref().unwrap().signal, None);
        let killed = fold(&initial_terminal_state(), &[json!({"type": "exit", "code": 1, "signal": 9})]);
        assert_eq!(killed.exit.as_ref().unwrap().signal, Some(9));
        assert_eq!(terminal_status_label(&killed), "exited");
    }

    #[test]
    fn leaves_a_closing_session_closing_through_an_exit() {
        let state = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "closing"}), json!({"type": "exit", "code": 0})]);
        assert_eq!(state.phase, TerminalPhase::Closing);
    }

    #[test]
    fn announces_each_phase_as_the_screen_reader_hears_it() {
        assert_eq!(terminal_announcement(&initial_terminal_state()), "Terminal starting");
        let live = fold(&initial_terminal_state(), &[json!({"type": "created", "id": "t1"}), json!({"type": "output"})]);
        assert_eq!(terminal_announcement(&live), "Terminal ready");
        let exited = fold(&initial_terminal_state(), &[json!({"type": "exit", "code": 3})]);
        assert_eq!(terminal_announcement(&exited), "Terminal exited with code 3");
        let killed = fold(&initial_terminal_state(), &[json!({"type": "exit", "code": 1, "signal": 9})]);
        assert_eq!(terminal_announcement(&killed), "Terminal exited with code 1 (signal 9)");
        let bare = fold(&initial_terminal_state(), &[json!({"type": "exit", "code": 0}), json!({"type": "closing"})]);
        let _ = bare;
        assert_eq!(terminal_announcement(&fold(&initial_terminal_state(), &[json!({"type": "closing"})])), "Terminal closing");
        let failed = fold(&initial_terminal_state(), &[json!({"type": "fail", "error": "gone"})]);
        assert_eq!(terminal_announcement(&failed), "Terminal failed: gone");
        let unknown = fold(&initial_terminal_state(), &[json!({"type": "fail", "error": ""})]);
        assert_eq!(terminal_announcement(&unknown), "Terminal failed: unknown error");
    }
}
