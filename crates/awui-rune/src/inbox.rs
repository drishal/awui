//! The sidebar's sessions as the web's unified inbox has them (`UnifiedRecentSidebar.tsx`): Pinned, Needs you, Working,
//! Done, Idle and Snoozed, each a section with its own head and fold, holding only the sessions worked in here (the
//! server's `inbox` mark), pinned, asking or running. The rules are `awui_view::unified_navigation::inbox_sections`, and a
//! row's words come from `awui_view::session_state` and `awui_view::words`, so the list reads as the browser's does.
//!
//! The listing is read through `awui_client` (`GET /api/sessions`); this module turns it into the rows and items the
//! sidebar draws. A window with no server builds the same overview from the demo's invented inbox, so every mode goes
//! through one path.

use awui_view::session_groups::{ProjectSession, SessionsOverview, is_working, recency};
use awui_view::session_state::{RowOptions, row_title};
use awui_view::unified_navigation::inbox_sections;
use awui_view::words::ago;

use crate::feed::{Row, RowState};
use crate::icons::Glyph;
use crate::ui::icons;

/// The inbox's sections in the web's draw order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Pinned,
    Needs,
    Working,
    Done,
    Idle,
    Snoozed,
}

pub const SECTIONS: [Section; 6] = [Section::Pinned, Section::Needs, Section::Working, Section::Done, Section::Idle, Section::Snoozed];

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Section::Pinned => "Pinned",
            Section::Needs => "Needs you",
            Section::Working => "Working",
            Section::Done => "Done",
            Section::Idle => "Idle",
            Section::Snoozed => "Snoozed",
        }
    }

    pub fn glyph(self) -> Glyph {
        match self {
            Section::Pinned => icons::PIN,
            Section::Needs => icons::WARNING,
            Section::Working => icons::RAYS,
            Section::Done => icons::CHECK,
            Section::Idle => icons::DOT,
            Section::Snoozed => icons::CLOCK,
        }
    }

    /// Whether the section starts folded: the web keeps Done and Snoozed closed until opened (`inboxDoneOpen`, `inboxSnoozedOpen`).
    pub fn starts_folded(self) -> bool {
        matches!(self, Section::Done | Section::Snoozed)
    }
}

/// The folds a fresh window starts with, by section.
pub fn initial_folds() -> [bool; 6] {
    SECTIONS.map(Section::starts_folded)
}

/// One item of the sidebar's list: a section's head, or one session by its index in the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarItem {
    GroupHead { group: usize, count: usize },
    Session(usize),
}

/// The listing as the sidebar draws it: every row in section order, and each section's rows by index.
#[derive(Clone, Debug, Default)]
pub struct Inbox {
    pub rows: Vec<Row>,
    pub sections: [Vec<usize>; 6],
}

/// A harness id as people read it. The server's own names come with its harness list; these are the built-ins'.
pub fn harness_name(id: &str) -> &str {
    match id {
        "pi" => "Pi",
        "omp" => "omp",
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "hermes" => "Hermes",
        "grok" => "Grok Build",
        "dsh" => "DeepSeek Harness",
        "awui" => "Awui",
        "fake" => "Fake",
        "fake-b" => "Fake B",
        other => other,
    }
}

fn row_of(overview: &SessionsOverview, s: &ProjectSession, state: RowState, now_ms: f64) -> Row {
    let project = overview.workspaces.iter().find(|w| w.id == s.workspace_id).map_or_else(|| s.workspace_id.clone(), |w| w.name.clone());
    Row {
        title: row_title(s, &RowOptions::default()),
        subtitle: project,
        time: s.updated_at.as_ref().map(|_| ago(recency(s), now_ms)).unwrap_or_default(),
        state,
        harness: s.harness_id.clone(),
        id: s.id.clone(),
        live_chat: s.live_chat_id.clone(),
        workspace: s.workspace_id.clone(),
        harness_id: s.harness_id.clone(),
        handover: s.handover.unwrap_or(false),
        computer: s.computer.clone(),
        detail: Some(s.clone()),
    }
}

/// One muted subline: agent status words before the project it belongs to.
fn row_subline(session: &ProjectSession, tag: Option<awui_view::recent_view::ProjectTag>) -> Option<String> {
    use awui_view::session_state::{RowSubline, TagFact};
    match awui_view::session_state::row_subline(session, &awui_view::session_state::RowOptions { tag, ..Default::default() })? {
        RowSubline::Tag { tag, fact: Some(TagFact::State { word, note }) } => Some([word, note.unwrap_or_default(), tag.name].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")),
        RowSubline::Tag { tag, fact: Some(TagFact::Words { text }) } => Some(format!("{text} · {}", tag.name)),
        RowSubline::Tag { tag, .. } => Some(tag.name),
        RowSubline::Agent { text, .. } | RowSubline::Branch { text } | RowSubline::Origin { text } => Some(text),
    }
}

/// Sort the listing into the inbox's sections (`inbox_sections`) and make each session a drawn row.
pub fn inbox(overview: &SessionsOverview, now_ms: f64) -> Inbox {
    inbox_for(overview, now_ms, None)
}

/// The normal list, or the presence menu's reversible one-computer filter.
pub fn inbox_for(overview: &SessionsOverview, now_ms: f64, computer: Option<&str>) -> Inbox {
    let filtered;
    let sessions = if let Some(id) = computer {
        filtered = overview.sessions.iter().filter(|session| session.computer.as_ref().is_some_and(|computer| computer.id == id)).cloned().collect::<Vec<_>>();
        &filtered
    } else { &overview.sessions };
    let sections = inbox_sections(sessions, now_ms);
    let lists = [&sections.pinned, &sections.needs, &sections.working, &sections.done, &sections.idle, &sections.snoozed];
    let mut out = Inbox::default();
    // A linked computer's unworked rows stay browsable without raising local attention.
    let mut remote: Vec<&ProjectSession> = sessions.iter().filter(|session| session.computer.is_some() && session.inbox != Some(true) && session.pinned != Some(true)).collect();
    remote.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    for (slot, list) in lists.into_iter().enumerate() {
        let sessions: Box<dyn Iterator<Item = &ProjectSession>> = if slot == 5 { Box::new(list.iter().chain(remote.iter().copied())) } else { Box::new(list.iter()) };
        for session in sessions {
            // A row's mark says what it is doing now, whichever section holds it (a pinned chat can be asking).
            let state = if session.asking == Some(true) {
                RowState::Asking
            } else if is_working(session.status.as_ref()) {
                RowState::Working
            } else if session.settled == Some(true) {
                RowState::Done
            } else {
                RowState::Idle
            };
            out.sections[slot].push(out.rows.len());
            let mut row = row_of(overview, session, state, now_ms);
            row.subtitle = row_subline(session, awui_view::recent_view::project_tag(overview, session)).unwrap_or(row.subtitle);
            out.rows.push(row);
        }
    }
    // Unified skips ordinary local sessions never worked in here. Classic still needs every row addressable.
    let seen: std::collections::HashSet<&str> = out.rows.iter().map(|row| row.id.as_str()).collect();
    let mut extra: Vec<&ProjectSession> = sessions.iter().filter(|session| {
        (session.archived == Some(true) || (session.computer.is_none() && session.inbox != Some(true) && session.pinned != Some(true)))
            && !seen.contains(session.id.as_str())
    }).collect();
    drop(seen);
    extra.sort_by(|a, b| recency(b).total_cmp(&recency(a)));
    for session in extra {
        let state = if session.asking == Some(true) { crate::feed::RowState::Asking } else if session.settled == Some(true) { crate::feed::RowState::Done } else { crate::feed::RowState::Idle };
        let mut row = row_of(overview, session, state, now_ms);
        row.subtitle = row_subline(session, awui_view::recent_view::project_tag(overview, session)).unwrap_or(row.subtitle);
        out.rows.push(row);
    }
    out
}

/// The list the sidebar scrolls: each section with rows is a head, and its rows follow unless it is folded.
pub fn items(inbox: &Inbox, folded: &[bool; 6]) -> Vec<SidebarItem> {
    let mut out = Vec::with_capacity(inbox.rows.len() + SECTIONS.len());
    for (group, rows) in inbox.sections.iter().enumerate() {
        if rows.is_empty() {
            continue;
        }
        out.push(SidebarItem::GroupHead { group, count: rows.len() });
        if !folded[group] {
            out.extend(rows.iter().copied().map(SidebarItem::Session));
        }
    }
    out
}

/// The listing a running server gives, read through `awui_client` and taken as the web's overview shape.
pub fn fetch(base: &str) -> Result<SessionsOverview, String> {
    let client = awui_client::Client::new(base).map_err(|e| e.to_string())?;
    // With `computers=1` the server adds each linked computer's sessions, tagged with their computer (owner decision 5).
    let listed = client.sessions_with_computers().map_err(|e| e.to_string())?;
    // The client's summaries keep every field they do not name, so the round trip loses nothing the view reads.
    serde_json::to_value(listed).and_then(serde_json::from_value).map_err(|e| format!("the listing is not the shape the sidebar reads: {e}"))
}

/// An instant as the server writes one (`2026-12-09T10:00:00.000Z`), for the demo's invented sessions.
fn iso_utc(ms: f64) -> String {
    let secs = (ms / 1000.0).floor() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// The demo's invented inbox as an overview: the same 300 rows, asking, running, done or idle, in one project per subject.
pub fn demo_overview(rows: &[Row], now_ms: f64) -> SessionsOverview {
    let mut overview = SessionsOverview::default();
    for (i, r) in rows.iter().enumerate() {
        if !overview.workspaces.iter().any(|w| w.id == r.subtitle) {
            overview.workspaces.push(awui_client::Workspace { id: r.subtitle.clone(), path: format!("~/{}", r.subtitle), name: r.subtitle.clone(), direnv: None });
        }
        // The demo's ages are words; a fixed minute per row keeps the order (and every still) the same on each launch.
        let at = now_ms - (i as f64) * 47.0 * 60_000.0;
        overview.sessions.push(ProjectSession {
            id: format!("demo-{i}"),
            harness_id: r.harness.clone(),
            title: r.title.clone(),
            updated_at: Some(iso_utc(at)),
            workspace_id: r.subtitle.clone(),
            status: matches!(r.state, RowState::Working).then_some(awui_client::ChatStatus::Running),
            asking: matches!(r.state, RowState::Asking).then_some(true),
            settled: matches!(r.state, RowState::Done).then_some(true),
            inbox: Some(true),
            pinned: (i == 14).then_some(true),
            ..Default::default()
        });
    }
    overview
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, f: impl FnOnce(&mut ProjectSession)) -> ProjectSession {
        let mut s = ProjectSession { id: id.into(), harness_id: "pi".into(), title: format!("Chat {id}"), workspace_id: "w".into(), inbox: Some(true), updated_at: Some("2026-12-09T10:00:00Z".into()), ..Default::default() };
        f(&mut s);
        s
    }

    #[test]
    fn an_instant_reads_as_the_server_writes_it() {
        assert_eq!(iso_utc(1_795_694_400_000.0), "2026-11-26T12:00:00.000Z");
        assert_eq!(iso_utc(0.0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn sessions_fall_into_the_web_sections_and_only_open_ones_show() {
        let overview = SessionsOverview {
            workspaces: vec![awui_client::Workspace { id: "w".into(), path: "/w".into(), name: "webui".into(), direnv: None }],
            sessions: vec![
                session("a", |s| s.asking = Some(true)),
                session("b", |s| s.status = Some(awui_client::ChatStatus::Running)),
                session("c", |_| {}),
                session("d", |s| s.settled = Some(true)),
                session("e", |s| s.inbox = None),
            ],
            ..Default::default()
        };
        let inbox = inbox(&overview, 1_796_000_000_000.0);
        // Classic still needs the unworked row addressable, so it sits in `rows`; the unified sections must not list it.
        assert_eq!(inbox.sections.iter().map(|section| section.len()).sum::<usize>(), 4, "a local session never worked in here stays out of the inbox");
        assert!(inbox.rows.iter().any(|row| row.id == "e"), "but the classic list can still reach it");
        let titles = |section: usize| inbox.sections[section].iter().map(|&i| inbox.rows[i].title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(1), ["Chat a"]);
        assert_eq!(titles(2), ["Chat b"]);
        assert_eq!(titles(3), ["Chat d"]);
        assert_eq!(titles(4), ["Chat c"]);
        assert_eq!(inbox.rows[0].subtitle, "webui");
        let list = items(&inbox, &initial_folds());
        assert!(list.contains(&SidebarItem::GroupHead { group: 3, count: 1 }), "Done keeps its head while folded");
        assert!(!list.contains(&SidebarItem::Session(inbox.sections[3][0])), "and hides its rows");
    }

    #[test]
    fn a_remote_row_stays_browsable_without_claiming_local_attention() {
        let overview = SessionsOverview {
            sessions: vec![
                session("remote", |session| { session.inbox = Some(false); session.computer = Some(awui_client::ComputerInfo { id: "desk0001".into(), name: "Desk".into(), state: awui_client::ComputerState::Online }); }),
                session("unworked", |session| session.inbox = Some(false)),
            ],
            ..Default::default()
        };
        let inbox = inbox(&overview, 1_796_000_000_000.0);
        assert_eq!(inbox.sections.iter().map(|section| section.len()).sum::<usize>(), 1, "only the remote row is in a unified section");
        assert_eq!(inbox.sections[5], [0], "the unworked remote row is Browse, not Needs you or Working");
        assert_eq!(inbox.rows[0].computer.as_ref().map(|computer| computer.name.as_str()), Some("Desk"));
        let row = row_of(&overview, &overview.sessions[0], RowState::Working, 1_796_000_000_000.0);
        assert_eq!(row.state, RowState::Working, "its own activity remains visible in that section");
    }

    #[test]
    fn the_demo_inbox_lists_every_row_once_and_a_fold_keeps_its_head() {
        let now = 1_796_000_000_000.0;
        let inbox = inbox(&demo_overview(&crate::feed::inbox(300), now), now);
        assert_eq!(inbox.rows.len(), 300);
        let open = items(&inbox, &[false; 6]);
        let mut shown: Vec<usize> = open.iter().filter_map(|i| match i { SidebarItem::Session(i) => Some(*i), _ => None }).collect();
        shown.sort_unstable();
        assert_eq!(shown, (0..300).collect::<Vec<_>>(), "every session is listed once");
        assert_eq!(inbox.sections[1].len(), 1, "the one asking row needs the person");
        let mut folded = [false; 6];
        folded[1] = true;
        let less = items(&inbox, &folded);
        assert_eq!(less.len(), open.len() - 1);
        assert!(less.contains(&SidebarItem::GroupHead { group: 1, count: 1 }));
    }
}
