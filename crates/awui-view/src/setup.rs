//! The first-run screens' pure side (`src/web/setup.ts` ported): which agents were found, what each row says and offers,
//! and the one settings patch the answers become. Rune's setup_ui.rs draws it; the browser's SetupScreen.tsx draws the
//! same answers, and a shared golden keeps the two word for word alike.
use awui_api::{HarnessStatus, SetupAgent, SetupInfo};
use serde_json::{Value, json};

use crate::agent_order::set_harness_on;

/// What a row's one button does, beside its switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAction { SignIn, Cancel, Check, Install }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupRow {
    pub harness: HarnessStatus,
    pub line: String,
    /// The line asks for something: drawn in the caution ink.
    pub caution: bool,
    pub action: Option<SetupAction>,
    /// Found and able to start, so it can be switched on.
    pub ready: bool,
    /// The sign-in page, for a browser that did not open by itself, or the page that says how to install it.
    pub page: Option<String>,
}

/// Found on this computer, then the others awui works with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupRows {
    pub found: Vec<SetupRow>,
    pub others: Vec<SetupRow>,
}

fn row_of(harness: &HarnessStatus, agent: Option<&SetupAgent>) -> SetupRow {
    let row = |line: String, caution: bool, action: Option<SetupAction>, page: Option<&String>| SetupRow { harness: harness.clone(), line, caution, action, ready: harness.available, page: page.cloned() };
    if !harness.available {
        return match agent {
            Some(agent) if !agent.installed => row("Not installed".into(), false, agent.install_page.as_ref().map(|_| SetupAction::Install), agent.install_page.as_ref()),
            _ => row(format!("Didn't start: {}", harness.reason.as_deref().unwrap_or("it gave no reason")), true, Some(SetupAction::Check), None),
        };
    }
    let version = harness.version.as_deref().unwrap_or("Ready");
    match agent.and_then(|agent| agent.sign_in.as_deref().map(|state| (agent, state))) {
        Some((agent, "waiting")) => row("Finish signing in in your browser".into(), false, Some(SetupAction::Cancel), agent.sign_in_page.as_ref()),
        Some((agent, "out")) => row(if agent.sign_in_failed { "Sign-in did not finish" } else { "Installed, not signed in" }.into(), true, Some(SetupAction::SignIn), None),
        Some((_, "in")) => row(format!("{version} · Signed in"), false, None, None),
        _ => row(version.into(), false, None, None),
    }
}

/// The agents on this computer first, in menu order, then the others awui works with. awui's own chat agent is not
/// something a person installs, and comes with Pi, so it is not asked about.
pub fn setup_rows(harnesses: &[HarnessStatus], info: Option<&SetupInfo>) -> SetupRows {
    let rows = harnesses.iter().filter(|h| !h.capabilities.web_only).map(|h| row_of(h, info.and_then(|info| info.agents.get(&h.id))));
    // Until the server has said which are missing, one that cannot start is not listed as broken.
    let missing = |row: &SetupRow| !row.ready && !info.and_then(|info| info.agents.get(&row.harness.id)).is_some_and(|agent| agent.installed);
    let (others, found): (Vec<_>, Vec<_>) = rows.partition(missing);
    let others = if info.is_some() { others } else { others.into_iter().map(|row| SetupRow { line: "Looking…".into(), caution: false, action: None, ..row }).collect() };
    SetupRows { found, others }
}

/// Switch one agent; the last one that is on and can start stays on.
pub fn setup_toggle(found: &[SetupRow], off: &[String], id: &str, on: bool) -> Vec<String> {
    let ids: Vec<String> = found.iter().filter(|row| row.ready).map(|row| row.harness.id.clone()).collect();
    set_harness_on(&ids, off, id, on).unwrap_or_else(|| off.to_vec())
}

/// The answers as Settings saves them. Agents nobody was asked about keep the switch they had.
pub fn setup_patch(off: &[String], sidebar_layout: &str, theme: &str, harnesses: &[HarnessStatus]) -> Value {
    let off: Vec<&String> = off.iter().filter(|id| harnesses.iter().any(|h| &h.id == *id)).collect();
    json!({ "harnessesOff": off, "sidebarLayout": sidebar_layout, "theme": theme })
}

/// Whether a login is waiting for the person, so the screen keeps asking how it went.
pub fn setup_waiting(info: Option<&SetupInfo>) -> bool {
    info.is_some_and(|info| info.agents.values().any(|agent| agent.sign_in.as_deref() == Some("waiting")))
}
