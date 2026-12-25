//! Runtime proof for the agent dashboard (`dashboard_ui.rs`): the board's columns,
//! cards, nested child, PR badge, preview line, filters, room opening, empty states,
//! and the per-project PR reads against a loopback fixture asserting exact requests.
//! Memory prefs only; no real server is touched.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use crate::*;

fn runtime(s: State, w: f32, h: f32) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, (w, h), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..6 {
        rt.frame(0.0);
    }
    rt
}

fn board_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    crate::dashboard_ui::sample(&mut s);
    crate::dashboard_ui::open(&mut s);
    crate::dashboard_ui::sample(&mut s);
    s.dashboard.open = true;
    s
}

fn has(rt: &rune::Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn text_of(rt: &rune::Runtime<State>, key: &str) -> Option<String> {
    rt.elements().iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).and_then(|e| e.text.clone())
}

fn settle_frames(rt: &mut rune::Runtime<State>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn board_shows_columns_cards_child_pr_preview_and_opens_a_room() {
    let mut rt = runtime(board_state(), 1280.0, 900.0);
    // Three columns, each holding two (the asking card + waiting room; the working
    // parent + running room; the bot's card + the plain done card).
    for words in ["Needs you", "Working", "Done"] {
        assert!(rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some(words)), "column {words} stands");
    }
    assert_eq!(text_of(&rt, "dashboard-count-Needs you").as_deref(), Some("2"));
    assert_eq!(text_of(&rt, "dashboard-count-Working").as_deref(), Some("2"));
    assert_eq!(text_of(&rt, "dashboard-count-Done").as_deref(), Some("2"));
    // The asking flag, the working parent with its nested delegated child and PR badge,
    // and the shared preview line on the parent's card.
    assert!(has(&rt, "dashboard-flag-needs-s-ask"), "the asking card flags needs you");
    assert!(has(&rt, "dashboard-card-s-busy"), "the working parent draws");
    assert!(has(&rt, "dashboard-child-s-kid"), "the delegated child nests under it");
    assert_eq!(text_of(&rt, "dashboard-child-state-s-kid").as_deref(), Some("working"));
    assert_eq!(text_of(&rt, "dashboard-pr-s-busy").as_deref(), Some("PR open"));
    assert!(text_of(&rt, "dashboard-card-line-s-busy").is_some_and(|line| line.contains("Columns are wired")), "the preview line draws");
    assert!(has(&rt, "dashboard-room-release"), "the waiting room draws as a card");
    assert!(has(&rt, "dashboard-room-pending-release"), "its waiting flag draws");

    // Opening the room card closes the board and opens the room.
    rt.click("dashboard-room-main-release");
    settle_frames(&mut rt);
    assert!(!rt.state.dashboard.open, "the board closes");
    assert!(rt.state.room_ui.view, "the room opens");
}

#[test]
fn project_filter_narrows_the_board_and_empty_columns_speak() {
    let mut rt = runtime(board_state(), 1280.0, 900.0);
    rt.click("dashboard-filter-project");
    settle_frames(&mut rt);
    assert!(has(&rt, "dashboard-filter-menu"), "the project menu opens");
    // Options: Every project (5), awui (4), dotfiles (1) — pick dotfiles.
    rt.click("dashboard-filter-project-2");
    settle_frames(&mut rt);
    assert_eq!(rt.state.dashboard.project, "ws2");
    assert!(has(&rt, "dashboard-card-s-bot"), "the dotfiles card stands");
    assert!(!has(&rt, "dashboard-card-s-busy"), "the awui card falls away");
    assert_eq!(text_of(&rt, "dashboard-empty-needs").as_deref(), Some("Nothing waiting on you."));

    // A board with nothing in it says why in every column.
    let mut empty = State::new();
    empty.prefs = crate::prefs::Prefs::memory();
    empty.player.no_stream = true;
    crate::dashboard_ui::open(&mut empty);
    let rt = runtime(empty, 1280.0, 900.0);
    assert_eq!(text_of(&rt, "dashboard-empty-needs").as_deref(), Some("Nothing waiting on you."));
    assert_eq!(text_of(&rt, "dashboard-empty-working").as_deref(), Some("Nothing is running."));
    assert_eq!(text_of(&rt, "dashboard-empty-done").as_deref(), Some("Nothing finished yet."));
}
#[test]
fn cards_and_child_rows_keep_the_web_padding_and_device_filters_wrap() {
    let rt = runtime(board_state(), 1280.0, 900.0);
    let info = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} draws"));
    let card = info("dashboard-card-s-busy").rect;
    let main = info("dashboard-card-main-s-busy").rect;
    assert!((main[1] - card[1]).abs() < 0.1, "the main row starts at the card's inner edge: {main:?} in {card:?}");
    let title = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Port the dashboard board")).expect("the title text");
    let title_row = info("dashboard-card-title-s-busy").rect;
    assert!((title_row[0] - main[0] - 10.0).abs() < 0.1 && (title_row[2] - (main[2] - 20.0)).abs() < 0.1, "the title row has 10px of padding on both sides after the border: {title_row:?} in {main:?}");
    assert!((title_row[1] - main[1] - 8.0).abs() < 0.1, "8px of content above the title row: {title_row:?} in {main:?}");
    assert!((title.rect[0] - title_row[0] - 14.0).abs() < 0.1, "8px dot then 6px gap: title {:?}", title.rect);
    let pr = info("dashboard-pr-s-busy");
    assert_eq!(pr.role, "link", "the badge is its own link outside the opening button");
    let children = info("dashboard-children-s-busy").rect;
    assert!((children[1] + children[3] - (card[1] + card[3] - 4.0)).abs() < 0.1, "4px below the child list before the outer edge: {children:?} in {card:?}");
    let child_row = info("dashboard-child-s-kid").rect;
    assert!((card[1] + card[3] - (child_row[1] + child_row[3]) - 4.0).abs() < 0.1, "the child list owns its 4px tail once, not padding plus margin; outer 1px border draws inside that edge: {child_row:?} in {card:?}");
    let child = info("dashboard-child-s-kid");
    assert_eq!(child.role, "button", "the child's whole row opens that child, as the web's button does");
    assert!((child.rect[2] - card[2]).abs() < 0.1, "the child has the card's full layout width, not 12px less again: {:?}", child.rect);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Draft the card layout") && (e.rect[0] - card[0] - 26.0).abs() < 12.0), "the child's title remains indented 18px, not lost in the host column");
    assert_eq!(text_of(&rt, "dashboard-count-Needs you").as_deref(), Some("2"), "counts include rooms but not the nested child");
}

#[test]
fn stacked_columns_and_filter_controls_still_leave_the_card_readable_on_a_phone() {
    let rt = runtime(board_state(), 390.0, 844.0);
    let info = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} draws"));
    let first = info("dashboard-column-needs").rect;
    let second = info("dashboard-column-working").rect;
    assert!(second[1] >= first[1] + first[3], "Needs you stacks above Working: {first:?} then {second:?}");
    assert!((first[2] - second[2]).abs() < 0.1, "one full-width column, not a squeezed grid");
    for (key, name) in [("dashboard-filter-project", "Project"), ("dashboard-filter-bot", "Bot"), ("dashboard-filter-pr", "Pull request")] {
        let control = info(key);
        assert_eq!(control.accessible_name.as_deref(), Some(name), "the field's name does not change with its value");
        assert_eq!(control.label.as_deref(), Some(name), "the native field carries a stable accessible label");
    }
    let main = info("dashboard-card-main-s-ask").rect;
    let title_row = info("dashboard-card-title-s-ask").rect;
    assert!((title_row[0] - main[0] - 10.0).abs() < 0.1 && (title_row[2] - (main[2] - 20.0)).abs() < 0.1, "the same 10px main inset on both sides at phone width: {title_row:?} in {main:?}");
    let project = info("dashboard-filter-project").rect;
    let bot = info("dashboard-filter-bot").rect;
    let pr = info("dashboard-filter-pr").rect;
    let close = info("dashboard-close").rect;
    assert!((project[1] - bot[1]).abs() < 0.1 && pr[1] > project[1] + 20.0 && close[2] < 90.0, "web's first row holds Project/Bot and PR wraps beneath: project {project:?} bot {bot:?} pr {pr:?} close {close:?}");
    assert!((close[1] + close[3] / 2.0 - (pr[1] + pr[3] / 2.0)).abs() < 0.1 && close[0] + close[2] <= 372.0, "Close stays beside the second-row PR: {close:?}");
    assert!((close[3] - 28.0).abs() < 0.1, "web's small ghost Close is 28 high, like the shared small_action helper: {close:?}");
}
fn read_request(socket: &mut TcpStream) -> String {
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        if input.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(input).unwrap()
}

#[test]
fn opening_reads_each_projects_pull_request_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let mut pr_seen = 0;
        while pr_seen < 2 {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            seen_tx.send(head.clone()).unwrap();
            let body = if head.contains("/workspaces/ws1/") {
                pr_seen += 1;
                r#"{"pr":{"url":"https://github.com/example/awui/pull/42","title":"Add the dashboard board","state":"OPEN","isDraft":false}}"#
            } else if head.contains("/workspaces/ws2/") {
                pr_seen += 1;
                r#"{"pr":null}"#
            } else {
                r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#
            };
            socket
                .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                .unwrap();
        }
    });

    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    crate::dashboard_ui::sample(&mut s);
    s.base = Some(base);
    // Opening against the fixture: the board reads each project's PR exactly once.
    crate::dashboard_ui::open(&mut s);
    let mut rt = runtime(s, 1280.0, 900.0);
    for _ in 0..400 {
        rt.update(|s, tx| {
            crate::poll(s, 0.016, tx);
        });
        rt.frame(0.016);
        if rt.state.dashboard.prs_read {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    server.join().unwrap();
    let seen: Vec<String> = seen_rx.try_iter().filter(|line| line.contains("/github/pr")).collect();
    assert_eq!(seen.len(), 2, "one read per project: {seen:?}");
    assert!(seen.iter().any(|line| line == "GET /api/workspaces/ws1/github/pr HTTP/1.1"), "ws1 read: {seen:?}");
    assert!(seen.iter().any(|line| line == "GET /api/workspaces/ws2/github/pr HTTP/1.1"), "ws2 read: {seen:?}");
    settle_frames(&mut rt);
    assert_eq!(text_of(&rt, "dashboard-pr-s-busy").as_deref(), Some("PR open"));
}

/// Frames that rebuilt the window over a second of a settled screen, with something always asking for the next frame.
fn rebuilds_in_a_second(s: State) -> u64 {
    let mut rt = runtime(s, 1280.0, 900.0);
    for _ in 0..120 { rt.frame(1.0 / 60.0); }
    let before = rt.stats.commits;
    for _ in 0..60 { rt.frame(1.0 / 60.0); }
    rt.stats.commits - before
}

#[test]
fn a_settled_board_and_a_shown_pairing_code_do_not_rebuild_every_frame() {
    assert_eq!(rebuilds_in_a_second(board_state()), 0, "the board");
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    crate::scene_computers(&mut s);
    crate::pairing_ui::open(&mut s);
    // The countdown reads the wall clock, so a second may turn (or a slow machine see a few) while these frames run.
    let rebuilt = rebuilds_in_a_second(s);
    assert!(rebuilt < 20, "the pairing countdown rebuilt {rebuilt} of 60 frames");
}
