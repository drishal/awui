//! `src/web/agent-status.ts` against `awui_view::agent_status`.
mod common;
use awui_view::{agent_status, session_groups::AgentStatusLine};
use common::{arg, check};
use serde_json::json;

#[test]
fn agent_status_answers_as_the_web_does() {
    check("agent-status", |fun, args| {
        Some(match fun {
            "agentStatusText" => json!(agent_status::agent_status_text(&arg::<AgentStatusLine>(args, 0))),
            _ => return None,
        })
    });
}
