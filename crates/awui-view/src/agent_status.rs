//! The words for an agent-set status line, ported from `src/web/agent-status.ts`.
//! Every client says the same state and sentence, without inferring a state from a comment.

use crate::session_groups::{AgentStatusLine, AgentStatusState};

/// The one short phrase for each agent-reported state.
pub const AGENT_STATUS_WORDS: &[(AgentStatusState, &str)] = &[(AgentStatusState::Working, "working"), (AgentStatusState::Blocked, "blocked"), (AgentStatusState::Review, "ready for review"), (AgentStatusState::Done, "done")];

/// Look up a state's display words.
pub const fn agent_status_word(state: AgentStatusState) -> &'static str {
    match state {
        AgentStatusState::Working => "working",
        AgentStatusState::Blocked => "blocked",
        AgentStatusState::Review => "ready for review",
        AgentStatusState::Done => "done",
    }
}

/// Say the state, then the agent's nonempty sentence after ` · `.
pub fn agent_status_text(line: &AgentStatusLine) -> String {
    let word = agent_status_word(line.state);
    if line.comment.is_empty() { word.into() } else { format!("{word} · {}", line.comment) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_state_then_the_agents_sentence() {
        assert_eq!(agent_status_word(AgentStatusState::Review), "ready for review");
        assert_eq!(AGENT_STATUS_WORDS, &[(AgentStatusState::Working, "working"), (AgentStatusState::Blocked, "blocked"), (AgentStatusState::Review, "ready for review"), (AgentStatusState::Done, "done")]);
        assert_eq!(agent_status_text(&AgentStatusLine { state: AgentStatusState::Blocked, comment: "waiting on CI".into(), at: 1 }), "blocked · waiting on CI");
        assert_eq!(agent_status_text(&AgentStatusLine { state: AgentStatusState::Done, comment: String::new(), at: 1 }), "done");
        assert_eq!(agent_status_text(&AgentStatusLine { state: AgentStatusState::Working, comment: "checking".into(), at: 1 }), "working · checking");
        assert_eq!(agent_status_text(&AgentStatusLine { state: AgentStatusState::Review, comment: String::new(), at: 1 }), "ready for review");
    }
}
