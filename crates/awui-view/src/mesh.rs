//! The Peers section's wording, ported from `src/web/mesh.ts`. This module decides only labels
//! and countdowns. The server owns peer and approval state; clocks enter as arguments.

use serde::{Deserialize, Serialize};

/// A six-digit SAS as a person compares it: `123-456`. Accept digits or existing spaces, but keep
/// malformed values untouched rather than guessing a new value.
pub fn sas_label(sas: &str) -> String {
    let digits: String = sas.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 6 && sas.chars().all(|c| c.is_ascii_digit() || c == ' ') { format!("{}-{}", &digits[..3], &digits[3..]) } else { sas.into() }
}

/// One transport's name as the peer list spells it.
pub fn transport_label(transport: &str) -> String {
    match transport {
        "tls" => "TLS".into(),
        "ssh" => "SSH".into(),
        _ => "Docker".into(),
    }
}

/// Where a peer's definition lives, in one short phrase.
pub fn source_label(source: &str) -> String { if source == "config" { "config.yml".into() } else { "saved here".into() } }

/// Remaining time in the largest whole nonzero unit. Anything at or past expiry is `expired`.
pub fn time_left(expires_at: f64, now: f64) -> String {
    let ms = expires_at - now;
    if ms <= 0.0 { return "expired".into(); }
    let minutes = (ms / 60_000.0).floor();
    if minutes >= 1.0 { format!("{minutes}m left") } else { format!("{}s left", ((ms / 1000.0).floor() as i64).max(1)) }
}

/// A task's state in the sidebar's own words; unknown values stay untouched.
pub fn task_state_label(state: &str) -> String {
    match state {
        "starting" => "Starting".into(),
        "running" => "Running".into(),
        "stopping" => "Stopping".into(),
        "idle" => "Finished".into(),
        "compacting" => "Compacting".into(),
        "error" => "Failed".into(),
        "disposed" => "Closed".into(),
        _ => state.into(),
    }
}

/// The approval data the owner reads: only bounded description and expiry, never prompt text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshApproval {
    pub peer_name: String,
    pub summary: String,
    pub expires_at: f64,
}

/// Who asks, for what, and how long the owner has left to answer.
pub fn approval_line(approval: &MeshApproval, now: f64) -> String {
    format!("{}: {} · {}", approval.peer_name, approval.summary, time_left(approval.expires_at, now))
}

/// A peer terminal's owner-facing label and bounds. Content never enters this line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshHostTerminal {
    pub peer_name: String,
    pub cwd: String,
    pub cols: f64,
    pub rows: f64,
    #[serde(default)]
    pub exited: bool,
}

/// Whose terminal it is, where it runs, its size, and whether it exited.
pub fn host_term_line(term: &MeshHostTerminal) -> String {
    format!("{}: {} · {}×{}{}", term.peer_name, term.cwd, term.cols, term.rows, if term.exited { " · exited" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sas_accept_only_six_digits_or_spaces() {
        assert_eq!(sas_label("123456"), "123-456");
        assert_eq!(sas_label("224 517"), "224-517");
        assert_eq!(sas_label("000000"), "000-000");
        assert_eq!(sas_label("1 2 3 4 5 6"), "123-456");
        for malformed in ["", "12345", "1234567", "12a45b", "123-456", "12345 6 7", "12\n456"] { assert_eq!(sas_label(malformed), malformed); }
    }

    #[test]
    fn names_transports_sources_and_states() {
        assert_eq!(transport_label("tls"), "TLS");
        assert_eq!(transport_label("ssh"), "SSH");
        assert_eq!(transport_label("docker"), "Docker");
        assert_eq!(transport_label("unknown"), "Docker");
        assert_eq!(source_label("config"), "config.yml");
        assert_eq!(source_label("ui"), "saved here");
        for (state, word) in [("starting", "Starting"), ("running", "Running"), ("stopping", "Stopping"), ("idle", "Finished"), ("compacting", "Compacting"), ("error", "Failed"), ("disposed", "Closed"), ("paused", "paused")] { assert_eq!(task_state_label(state), word); }
    }

    #[test]
    fn counts_whole_minutes_then_seconds_never_zero() {
        let now = 1_000_000.0;
        for (expires, expected) in [(now + 540_000.0, "9m left"), (now + 60_000.0, "1m left"), (now + 45_000.0, "45s left"), (now + 200.0, "1s left"), (now, "expired"), (now - 1.0, "expired"), (now + 999.0, "1s left")] { assert_eq!(time_left(expires, now), expected); }
    }

    #[test]
    fn approval_and_terminal_lines_include_only_owner_facts() {
        let approval = MeshApproval { peer_name: "lab-vm-3".into(), summary: "fs.write into ~/code/app.ts".into(), expires_at: 300_000.0 };
        assert_eq!(approval_line(&approval, 0.0), "lab-vm-3: fs.write into ~/code/app.ts · 5m left");
        assert_eq!(approval_line(&approval, 300_000.0), "lab-vm-3: fs.write into ~/code/app.ts · expired");
        let term = MeshHostTerminal { peer_name: "lab-vm-3".into(), cwd: "/srv/proj".into(), cols: 90.0, rows: 30.0, exited: false };
        assert_eq!(host_term_line(&term), "lab-vm-3: /srv/proj · 90×30");
        assert_eq!(host_term_line(&MeshHostTerminal { exited: true, ..term }), "lab-vm-3: /srv/proj · 90×30 · exited");
    }
}
