//! The chat header's identity facts, as the web words them (`App.tsx`'s `.chat-sub`, `team.ts`,
//! `agent-status.ts`, `header.css`): the one live status word and its dot tone, a bot thread's
//! memory chip, a delegated child's lineage chip, and the agent's own status line. Pure decisions
//! only; drawing stays in the clients.
//!
//! The status word's priority is the web's (`App.tsx`): a dropped stream outranks everything
//! ("Offline"/"Reconnecting"), then a waiting request ("Needs you", the row's one filled chip),
//! then the snapshot's own state word (`STATUS_LABEL` in `chat-stream.ts`). Dot tones are
//! `header.css`'s: running/compacting accent (pulsing), stopping warn, error/offline danger,
//! idle ok, starting/disposed the base muted dot.
//!
//! What gives way as the header narrows is also the web's container order (`header.css`): the
//! title ellipsises first, the agent status hides under 1000px of header, the lineage chip caps
//! at 20ch then 16ch, and the harness word hides under 760px — except on a phone's two-line
//! header (640px and under), where the second line has room for the harness word again and the
//! memory chip is the fact that goes instead.

use crate::session_groups::AgentStatusState;

/// The stream's connection, as the header and the status bar read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conn {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
}

impl Conn {
    /// The word the status bar gives each state (`StatusBar.tsx`'s `CONN_LABEL`).
    pub fn bar_word(self) -> &'static str {
        match self {
            Conn::Connecting => "Connecting",
            Conn::Connected => "Connected",
            Conn::Reconnecting => "Reconnecting",
            Conn::Disconnected => "Disconnected",
        }
    }
}

/// The project's folder name (`StatusBar.tsx`'s `folderName`): the last segment of the path,
/// the full path being the hover text in a bar this small.
pub fn folder_name(path: &str) -> &str {
    path.split(['/', '\\']).filter(|part| !part.is_empty()).next_back().unwrap_or(path)
}

/// An active room turn's label (`use-room-stream.ts`'s `TURN_STATUS_LABEL`), falling back to
/// the wire word itself for a state the map does not name.
pub fn room_turn_word(state: &str) -> String {
    let word = match state {
        "queued" => "Queued",
        "running" => "Working",
        "waiting_for_user" => "Waiting for you",
        "stopping" => "Stopping",
        "stopped" => "Stopped",
        "done" => "Done",
        "failed" => "Failed",
        "interrupted" => "Interrupted by a restart",
        other => return other.to_string(),
    };
    word.to_string()
}

/// A status fact's ink: the dot in the header, the word's colour in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Accent,
    Warn,
    Danger,
    Muted,
}

/// The header's one live fact: its word, its dot's tone, and whether it draws as the filled
/// "Needs you" chip (only while online — an offline header's dot is the danger mark instead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderStatus {
    pub word: String,
    pub tone: Tone,
    pub asking_chip: bool,
}

/// The web's status word for a snapshot state (`STATUS_LABEL`), with `header.css`'s dot tone.
pub fn status_word(raw_status: &str, conn: Conn, pending: usize) -> HeaderStatus {
    match conn {
        Conn::Disconnected => return HeaderStatus { word: "Offline".into(), tone: Tone::Danger, asking_chip: false },
        Conn::Reconnecting => return HeaderStatus { word: "Reconnecting".into(), tone: Tone::Danger, asking_chip: false },
        // A stream still connecting has said nothing false yet: the snapshot's word stands.
        Conn::Connecting | Conn::Connected => {}
    }
    if pending > 0 {
        return HeaderStatus { word: "Needs you".into(), tone: Tone::Warn, asking_chip: true };
    }
    let (word, tone) = match raw_status {
        "starting" => ("Starting", Tone::Muted),
        "running" => ("Working", Tone::Accent),
        "stopping" => ("Stopping", Tone::Warn),
        "compacting" => ("Compacting", Tone::Accent),
        "error" => ("Error", Tone::Danger),
        "disposed" => ("Closed", Tone::Muted),
        _ => ("Idle", Tone::Ok),
    };
    HeaderStatus { word: word.into(), tone, asking_chip: false }
}

/// What a bot thread's memory chip says (`team.ts`'s `memoryChipWords`): nothing while memory is
/// off or holds nothing.
pub fn memory_chip_words(memory_enabled: Option<bool>, memory_bytes: Option<i64>) -> Option<String> {
    if memory_enabled == Some(false) {
        return None;
    }
    let bytes = memory_bytes.unwrap_or(0);
    if bytes <= 0 {
        return None;
    }
    Some(if bytes < 1024 {
        format!("Memory · {bytes} B")
    } else {
        format!("Memory · {:.1} KB", bytes as f64 / 1024.0)
    })
}

/// A lineage chip's words (`LineageChip.tsx`): who delegated this chat, or the unnamed parent.
pub fn lineage_chip_words(parent_title: Option<&str>) -> String {
    let title = parent_title.filter(|t| !t.trim().is_empty()).unwrap_or("another chat");
    format!("Delegated by {title}")
}

/// The agent status line's word (`agent-status.ts`'s `AGENT_STATUS_WORDS`).
pub fn agent_status_word(state: AgentStatusState) -> &'static str {
    match state {
        AgentStatusState::Working => "working",
        AgentStatusState::Blocked => "blocked",
        AgentStatusState::Review => "ready for review",
        AgentStatusState::Done => "done",
    }
}

/// What a row says: the state's word, and the agent's own sentence when it wrote one.
pub fn agent_status_text(state: AgentStatusState, comment: &str) -> String {
    let word = agent_status_word(state);
    if comment.is_empty() {
        word.to_string()
    } else {
        format!("{word} · {comment}")
    }
}

/// The agent status line's ink (`header.css`'s `.chat-agent-status`): blocked warns, review and
/// done read ok, working stays quiet.
pub fn agent_status_tone(state: AgentStatusState) -> Tone {
    match state {
        AgentStatusState::Blocked => Tone::Warn,
        AgentStatusState::Review | AgentStatusState::Done => Tone::Ok,
        AgentStatusState::Working => Tone::Muted,
    }
}

/// The header widths (`header.css`'s container queries and phone block) at which facts give way.
pub const AGENT_STATUS_MIN_W: f64 = 1000.0;
pub const HARNESS_MIN_W: f64 = 760.0;
/// At this header width and under, the header draws two lines (the web's phone block, on the
/// header's own width as its container queries are).
pub const TWO_LINE_MAX_W: f64 = 640.0;

/// Which identity facts the header row has room for at a measured header width. `None` is the
/// first frame, which has no width yet and draws wide (the clients' other narrow checks do the
/// same, so nothing flashes folded on load).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub show_agent_status: bool,
    pub show_harness: bool,
    pub show_memory: bool,
    /// The lineage chip's width cap, in ch (the web's 28/20/16 steps).
    pub lineage_max_ch: u32,
}

/// Whether this header draws the phone's two lines: title whole on the first, the crumb and the
/// facts sharing the second.
pub fn two_line_phone(header_width: Option<f64>) -> bool {
    header_width.is_some_and(|w| w <= TWO_LINE_MAX_W)
}

/// The facts visible at `header_width`; on the two-line phone header the harness word returns
/// (its colour's tab is in the drawer) and the memory chip is cut instead.
pub fn facts(header_width: Option<f64>, two_line: bool) -> Facts {
    let width = header_width.unwrap_or(f64::INFINITY);
    Facts {
        show_agent_status: width >= AGENT_STATUS_MIN_W && !two_line,
        show_harness: two_line || width >= HARNESS_MIN_W,
        show_memory: !two_line,
        lineage_max_ch: if two_line { 16 } else if width < AGENT_STATUS_MIN_W { 20 } else { 28 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_stream_outranks_the_run_and_the_ask() {
        let offline = status_word("running", Conn::Disconnected, 2);
        assert_eq!(offline.word, "Offline");
        assert_eq!(offline.tone, Tone::Danger);
        assert!(!offline.asking_chip);
        let reconnecting = status_word("compacting", Conn::Reconnecting, 0);
        assert_eq!(reconnecting.word, "Reconnecting");
        assert_eq!(reconnecting.tone, Tone::Danger);
    }

    #[test]
    fn a_waiting_request_is_the_filled_chip_unless_offline() {
        let asking = status_word("running", Conn::Connected, 1);
        assert_eq!(asking.word, "Needs you");
        assert_eq!(asking.tone, Tone::Warn);
        assert!(asking.asking_chip);
    }

    #[test]
    fn every_snapshot_state_keeps_its_word_and_dot() {
        for (raw, word, tone) in [
            ("starting", "Starting", Tone::Muted),
            ("running", "Working", Tone::Accent),
            ("stopping", "Stopping", Tone::Warn),
            ("compacting", "Compacting", Tone::Accent),
            ("error", "Error", Tone::Danger),
            ("disposed", "Closed", Tone::Muted),
            ("idle", "Idle", Tone::Ok),
            ("something-else", "Idle", Tone::Ok),
        ] {
            let got = status_word(raw, Conn::Connected, 0);
            assert_eq!((got.word.as_str(), got.tone), (word, tone), "{raw}");
            assert!(!got.asking_chip, "{raw}");
        }
    }

    #[test]
    fn the_memory_chip_reads_nothing_while_off_or_empty() {
        assert_eq!(memory_chip_words(Some(false), Some(2048)), None);
        assert_eq!(memory_chip_words(None, Some(0)), None);
        assert_eq!(memory_chip_words(None, None), None);
        assert_eq!(memory_chip_words(None, Some(512)).as_deref(), Some("Memory · 512 B"));
        assert_eq!(memory_chip_words(Some(true), Some(2048)).as_deref(), Some("Memory · 2.0 KB"));
        assert_eq!(memory_chip_words(Some(true), Some(1536)).as_deref(), Some("Memory · 1.5 KB"));
    }

    #[test]
    fn the_lineage_chip_names_the_parent_or_another_chat() {
        assert_eq!(lineage_chip_words(Some("Fix the queue")), "Delegated by Fix the queue");
        assert_eq!(lineage_chip_words(None), "Delegated by another chat");
        assert_eq!(lineage_chip_words(Some("  ")), "Delegated by another chat");
    }

    #[test]
    fn the_agent_status_line_reads_as_the_web_reads_it() {
        assert_eq!(agent_status_text(AgentStatusState::Working, ""), "working");
        assert_eq!(agent_status_text(AgentStatusState::Review, "tests pass"), "ready for review · tests pass");
        assert_eq!(agent_status_tone(AgentStatusState::Blocked), Tone::Warn);
        assert_eq!(agent_status_tone(AgentStatusState::Done), Tone::Ok);
        assert_eq!(agent_status_tone(AgentStatusState::Working), Tone::Muted);
    }

    #[test]
    fn facts_give_way_in_the_container_order() {
        // Wide desktop: everything, lineage at its full 28ch.
        assert_eq!(facts(Some(1280.0), false), Facts { show_agent_status: true, show_harness: true, show_memory: true, lineage_max_ch: 28 });
        // Under 1000px of header the agent's own line goes and lineage caps at 20ch.
        let f = facts(Some(999.0), false);
        assert!(!f.show_agent_status && f.show_harness && f.lineage_max_ch == 20);
        // Under 760px the harness word goes too; the state word never does.
        let f = facts(Some(759.0), false);
        assert!(!f.show_harness && f.show_memory && f.lineage_max_ch == 20);
        // The first frame has no width and draws wide.
        assert!(facts(None, false).show_agent_status && facts(None, false).show_harness);
    }

    #[test]
    fn the_status_bar_words_are_the_webs_four() {
        assert_eq!(Conn::Connecting.bar_word(), "Connecting");
        assert_eq!(Conn::Connected.bar_word(), "Connected");
        assert_eq!(Conn::Reconnecting.bar_word(), "Reconnecting");
        assert_eq!(Conn::Disconnected.bar_word(), "Disconnected");
        // Connecting never masks the snapshot word in the header.
        assert_eq!(status_word("running", Conn::Connecting, 0).word, "Working");
        assert_eq!(status_word("running", Conn::Connecting, 1).word, "Needs you");
    }

    #[test]
    fn folder_names_and_room_turns_read_as_the_web_reads_them() {
        assert_eq!(folder_name("/home/drishal/awui"), "awui");
        assert_eq!(folder_name("/home/drishal/awui/"), "awui");
        assert_eq!(folder_name("C:\\work\\repo"), "repo");
        assert_eq!(folder_name("awui"), "awui");
        assert_eq!(folder_name(""), "");
        assert_eq!(room_turn_word("running"), "Working");
        assert_eq!(room_turn_word("waiting_for_user"), "Waiting for you");
        assert_eq!(room_turn_word("interrupted"), "Interrupted by a restart");
        assert_eq!(room_turn_word("paused-by-server"), "paused-by-server");
    }

    #[test]
    fn the_phone_header_is_two_lines_and_keeps_the_harness_word() {
        assert!(two_line_phone(Some(390.0)));
        assert!(two_line_phone(Some(640.0)));
        assert!(!two_line_phone(Some(641.0)));
        assert!(!two_line_phone(None));
        let f = facts(Some(390.0), true);
        assert_eq!(f, Facts { show_agent_status: false, show_harness: true, show_memory: false, lineage_max_ch: 16 });
    }
}
