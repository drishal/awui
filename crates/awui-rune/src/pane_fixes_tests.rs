//! Runtime proof for the PANE-FIXES-a slices (gap ledger rows 18, 33, 17): the GitHub check
//! "View" link, the race breakdown chip and Refresh, and the terminal tab strip. Each test drives
//! the real Rune `Runtime` by role/name or key, with memory prefs only; nothing here opens a
//! browser (the headless runtime records URL requests) or touches a live server.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use rune::Runtime;

use crate::State;

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} is drawn; paths={:?}", elements.iter().filter_map(|e| e.key.as_deref().filter(|id| id.contains("context")).map(|id| (id, &e.path, e.exiting, e.rect))).collect::<Vec<_>>()))
}

#[test]
fn a_linked_check_draws_the_web_view_link_and_opens_its_page() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_github();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The sample's one linked check (the failing e2e run, sorted first) carries the web's word.
    let view = by_key(&elements, "check-view-0");
    assert_eq!(view.text.as_deref(), Some("View"), "{texts:?}");
    assert_eq!(view.role, "button");
    assert_eq!(view.label.as_deref(), Some("View the e2e (shard 3) check"));
    // The unlinked checks draw no View control at all.
    let views: Vec<_> = elements.iter().filter(|e| e.label.as_deref().is_some_and(|l| l.starts_with("View the"))).collect();
    assert_eq!(views.len(), 1, "{texts:?}");
    rt.click_by_role("button", "View the e2e (shard 3) check");
    // Headless, nothing opens: the exact page `gh` reported is the recorded request.
    assert_eq!(rt.take_url_requests(), ["https://github.com/drishal/awui/actions/runs/7"]);
}

/// One loopback read: records the request head, answers the recorded race fixture.
fn race_fixture_server() -> (u16, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Serve until the race read arrives; anything a background poll asks first gets an empty object.
        loop {
            let (mut socket, _) = match listener.accept() { Ok(pair) => pair, Err(_) => return };
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut input = Vec::new();
            let mut chunk = [0u8; 4096];
            let read = loop {
                match socket.read(&mut chunk) {
                    Ok(0) | Err(_) => break false,
                    Ok(n) => {
                        input.extend_from_slice(&chunk[..n]);
                        if input.windows(4).any(|w| w == b"\r\n\r\n") { break true; }
                    }
                }
            };
            if !read { return; }
            let head = String::from_utf8_lossy(&input).into_owned();
            if head.starts_with("GET /api/races/") {
                let _ = tx.send(head);
                let body = include_str!("../../awui-api/tests/fixtures/race.json");
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                return;
            }
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        }
    });
    (port, rx)
}

#[test]
fn a_race_member_shows_its_pile_chip_and_refresh_reads_the_race_again() {
    let (port, requests) = race_fixture_server();
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded(&format!("http://127.0.0.1:{port}/"), "chat-a", serde_json::json!({
        "chatId": "chat-a", "sessionId": "fake:chat-a", "harnessId": "fake", "title": "Ship it", "status": "idle", "items": [], "pending": [],
    })));
    s.apply_session();
    // A live window carries its server address on the state (the constructor sets it under --live);
    // the boot settings read and the Active-work reads stay parked, as in settings_rest_tests.
    s.base = Some(format!("http://127.0.0.1:{port}/"));
    s.settings_kicked = true;
    s.work_chat = Some("chat-a".into());
    s.work_at = crate::millis_now();
    s.ctx_open = false;
    s.races.open = true;
    s.races.race = Some(crate::race_ui::sample());
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1000.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The sample's first member changed 22 source lines and 22 test lines: the web chip's words.
    let chip = by_key(&elements, "race-breakdown-77777777-7777-4777-8777-777777777777");
    assert_eq!(chip.text.as_deref(), Some("Source 22 · Tests 22"), "{texts:?}");
    // The second member changed only source (the binary-free one file): no chip, as the web draws none.
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("race-breakdown-88888888-8888-4888-8888-888888888888")), "{texts:?}");
    rt.click_by_role("button", "Refresh");
    // The worker reads the race on the loopback fixture; pump the poll until its reply lands.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut t = 0.0;
    while rt.state.races.busy && std::time::Instant::now() < deadline {
        t += 1.0 / 60.0;
        rt.update(|s, tx| { crate::poll(s, t, tx); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!rt.state.races.busy, "the refresh answered, error={:?}", rt.state.races.error);
    let head = requests.recv_timeout(Duration::from_secs(5)).expect("the refresh reached the fixture");
    assert!(head.starts_with("GET /api/races/66666666-6666-4666-8666-666666666666 HTTP/1.1"), "{head}");
    // The fixture's prompt replaces the sample's: the read, not the sample, is on screen now.
    assert_eq!(rt.state.races.race.as_ref().map(|race| race.prompt.as_str()), Some("edit"));
}

fn computer(id: &str, name: &str, nickname: Option<&str>, state: &str, paused: bool, outbound: &str) -> awui_client::Computer {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": name, "nickname": nickname, "state": state, "paused": paused, "createdAt": 1,
        "grant": { "level": "full_control" }, "outboundGrant": { "level": outbound },
    })).expect("a computer row")
}

#[test]
fn only_an_online_full_control_computer_may_host_a_terminal() {
    let targets = crate::terminal_ui::computer_terminals(&[
        computer("lab00002", "Lab", Some("Labby"), "online", false, "full_control"),
        computer("desk0004", "Desk", None, "online", false, "full_control"),
        computer("laptop01", "Laptop", None, "online", false, "run_agents"),
        computer("lab00003", "Lab 3", None, "offline", false, "full_control"),
        computer("lab00004", "Lab 4", None, "online", true, "full_control"),
        computer("build003", "Build box", None, "identity_changed", false, "full_control"),
        computer("blank000", "  ", None, "online", false, "full_control"),
    ]);
    assert_eq!(targets, vec![
        crate::terminal_ui::ComputerTarget { id: "lab00002".into(), name: "Labby".into() },
        crate::terminal_ui::ComputerTarget { id: "desk0004".into(), name: "Desk".into() },
    ]);
}

#[test]
fn a_linked_terminal_creates_through_the_same_route_with_its_target() {
    use crate::term::transport::{TermHandle, tests::StandIn};
    let server = StandIn::start();
    let client = awui_client::Client::builder(&server.base).with_header("Cookie", "awui=private").build().unwrap();
    let target = awui_api::RemoteTerminalTarget { computer: "lab00002".into(), cwd: "/home/lab/awui".into(), client_request_id: Some("req-42".into()) };
    let handle = TermHandle::open_remote(client, "project", &target, 100, 30).unwrap();
    drop(handle);
    let requests = server.finish();
    let create = requests.iter().find(|r| r.method == "POST" && r.path == "/api/workspaces/project/terminal").expect("the create");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&create.body).unwrap(), serde_json::json!({"cols": 100, "rows": 30, "computer": "lab00002", "computerCwd": "/home/lab/awui", "clientRequestId": "req-42"}));
    assert!(requests.iter().any(|r| r.method == "GET" && r.path == "/api/workspaces/project/terminal/term/events"), "{requests:?}");
    assert!(requests.iter().any(|r| r.method == "DELETE"), "dropping the handle deletes the shell: {requests:?}");
}

#[test]
fn inset_work_frames_keep_their_twelve_pixel_boundary_and_fourthy_four_pixel_headers() {
    let mut s = State::new();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "frame-chat", serde_json::json!({"chatId": "frame-chat", "sessionId": "fake:frame-chat", "harnessId": "fake", "title": "Showcase", "status": "idle", "workspace": {"id": "demo", "name": "alpha", "path": "/demo"}, "items": [], "pending": []})));
    s.prefs = crate::prefs::Prefs::memory();
    s.settings_kicked = true;
    s.open_terminal();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let centre = by_key(&rt.elements(), "centre").rect;
    let slot = by_key(&rt.elements(), "file-slot-terminal").rect;
    let face = by_key(&rt.elements(), "file-pane").rect;
    let head = by_key(&rt.elements(), "pane-head").rect;
    assert_eq!(slot[0] - centre[0] - centre[2], 0.0, "the work slot occupies its shared boundary: {centre:?}, {slot:?}");
    assert_eq!((slot[1] + slot[3]) - (face[1] + face[3]), 12.0, "the bottom edge has the same inset");
    assert_eq!((face[0] - slot[0], face[1] - slot[1]), (12.0, 12.0), "the rounded face insets every edge");
    assert_eq!(head[3], crate::ui::HEADER_H, "the ordinary terminal header matches the web: {head:?}");
    rt.update(|s, _| s.open_github());
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    let github = by_key(&elements, "pane-head");
    assert!(github.rect[3] >= 44.0, "the GitHub two-line remote header is not squeezed below the shared height");
    rt.set_viewport((390.0, 844.0), 1.0);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let slot = by_key(&rt.elements(), "file-slot-github").rect;
    let face = by_key(&rt.elements(), "file-pane").rect;
    assert_eq!((slot[0], face[0], slot[2], face[2]), (0.0, 0.0, 390.0, 390.0), "a phone keeps the work body full width: {slot:?}, {face:?}");
}

#[test]
fn context_floats_over_work_then_pins_yields_and_demotes() {
    let mut s = State::new();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/subagents.json")));
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "frame-chat", serde_json::json!({"chatId": "frame-chat", "sessionId": "fake:frame-chat", "harnessId": "fake", "title": "Subagents", "status": "idle", "workspace": {"id": "demo", "name": "alpha", "path": "/demo"}, "items": [], "pending": []})));
    s.prefs = crate::prefs::Prefs::memory();
    s.settings_kicked = true;
    s.open_terminal();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    rt.click("head-tool-context");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let panel = by_key(&rt.elements(), "context-float-panel").rect;
    assert_eq!(panel[0] + panel[2], 1280.0 - 12.0, "float right edge: {panel:?}");
    assert!(panel[3] < crate::ui::HEADER_H + crate::ui::TAB_H + 700.0, "float takes content height within its cap: {panel:?}");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("terminal-pane")), "the terminal stays mounted under the float");
    let names: Vec<_> = rt.elements().into_iter().filter(|e| e.text.as_deref() == Some("Agents and lineage") || e.text.as_deref() == Some("Context and usage")).map(|e| e.text.unwrap()).collect();
    assert_eq!(names, ["Agents and lineage", "Context and usage"], "the real widgets retain their order");
    // Close the transient peek before docking, then let work suspend that explicit pin.
    rt.click("collapse-context");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    rt.click_by_role("button", "Close terminal");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    rt.click("head-tool-context");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    rt.click("pin-context");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.ctx_pinned, "pin is affirmative and native, not a seeded state");
    // Open work from the still-available header while docked: a suspended dock must not replace the live slot.
    rt.click_by_role("button", "Terminal");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.ctx_pinned, "pin stays requested while work is open");
    assert!(rt.find_by_role("region", "Chat context").is_err(), "the retained pin yields the row to live work");
    rt.click_by_role("button", "Close terminal");
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let dock = by_key(&rt.elements(), "context-dock").rect;
    assert_eq!(dock[0] + dock[2], 1268.0, "the returned pin follows the inset row; outer={:?} inner={:?} width={:?}", by_key(&rt.elements(), "context-dock-slot").rect, dock, crate::code_ui::pane_width_kind("context"));
    assert_eq!(dock[1], crate::ui::HEADER_H + 12.0, "the pinned face sits below the header with the web's 12px inset");
    assert_eq!(dock[2], 256.0, "the dock uses the same default 20vw face width as the web");
    assert_eq!(dock[3], 900.0 - crate::ui::HEADER_H - crate::ui::TAB_H - 24.0, "the inset card starts under the 37px row and ends before the work-area floor");
    assert!(rt.find_by_role("button", "Open contextual work details").is_err(), "pinning replaces rather than adds a 40px rail");
    rt.set_viewport((1080.0, 1920.0), 1.0);
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    assert!(!rt.state.ctx_pinned && rt.state.ctx_open, "narrowing demotes the pin to a float, without surprise re-pinning");
    assert!(by_key(&rt.elements(), "pin-context").disabled, "the portrait pin control names its unavailable action");
}

#[test]
fn github_fact_rows_keep_actions_between_dividers_and_level_with_labels() {
    let mut s = State::new();
    s.settings_kicked = true;
    let (status, view) = crate::github_ui::sample();
    s.github.status = Some(awui_api::GithubStatus { branch: Some("main".into()), upstream: None, ..status });
    s.github.view = Some(view);
    s.open_github();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..40 { rt.frame(1.0 / 60.0); }
    let elements = rt.elements();
    for name in ["branch", "upstream", "pr", "checks"] {
        let label = by_key(&elements, &format!("fact-{name}-label"));
        let value = by_key(&elements, &format!("fact-{name}-value"));
        assert!((label.rect[1] - value.rect[1]).abs() < 0.1 || name == "upstream", "{name}'s label and value share a line: {label:?}, {value:?}");
    }
    let watch = elements.iter().find(|e| e.text.as_deref() == Some("Watch this PR")).expect("watch action");
    let paragraph = elements.iter().find(|e| e.text.as_deref().is_some_and(|text| text.starts_with("One opt-in watch"))).expect("watch description");
    assert_eq!(watch.rect[0], paragraph.rect[0]);
    let push = by_key(&elements, "github-push");
    let tour = by_key(&elements, "github-tour");
    for (button, name) in [(push, "upstream"), (tour, "pr")] {
        let label = by_key(&elements, &format!("fact-{name}-label"));
        let row = by_key(&elements, &format!("fact-{name}"));
        assert_eq!(button.rect[3], 28.0, "the action is the web's small button");
        assert_eq!(button.rect[1], label.rect[1], "the action aligns with its {name} label");
        assert!(button.rect[1] >= row.rect[1] && button.rect[1] + button.rect[3] <= row.rect[1] + row.rect[3], "the {name} action stays within its own row");
    }
    for (index, (above, below)) in [("branch", "upstream"), ("upstream", "pr"), ("pr", "checks")].into_iter().enumerate() {
        let divider = by_key(&elements, &format!("github-fact-divider-{index}")).rect;
        let above = by_key(&elements, &format!("fact-{above}")).rect;
        let below = by_key(&elements, &format!("fact-{below}")).rect;
        assert!(above[1] + above[3] <= divider[1], "row content stays above its divider");
        assert!(below[1] >= divider[1] + divider[3], "next row starts below its divider");
    }
}

#[test]
fn the_tab_strip_switches_terminals_retries_and_reuses_a_linked_open() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.open_terminal();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    // No server here: the menu's computers are the fixture's read, fed in as the poll would land it.
    rt.update(|s, _| {
        s.term.targets = vec![crate::terminal_ui::ComputerTarget { id: "lab00002".into(), name: "Lab".into() }];
        s.term.tabs[0].label = "awui".into();
    });
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(!elements.iter().any(|e| e.key.as_deref() == Some("term-tabs-col")), "one terminal draws no strip");
    rt.click_by_role("button", "New terminal on\u{2026}");
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(texts(&elements).iter().any(|text| text == "New terminal on Lab"), "{:?}", texts(&elements));
    rt.click_by_role("button", "New terminal on Lab");
    rt.frame(0.0);
    assert!(texts(&rt.elements()).iter().any(|text| text == "folder on Lab"));
    // An empty folder opens nothing, as the web's disabled Open does.
    rt.click("term-folder-open");
    rt.frame(0.0);
    assert_eq!(rt.state.term.tabs.len(), 1);
    rt.update(|s, _| s.term.folder = rune::TextEdit::new("/home/lab/awui"));
    rt.frame(0.0);
    rt.click("term-folder-open");
    rt.frame(0.0);
    rt.frame(0.0);
    let remote_key = "computer:lab00002:/home/lab/awui".to_string();
    assert_eq!(rt.state.term.tabs.len(), 2);
    assert_eq!(rt.state.term.active_key, remote_key);
    let request_id = rt.state.term.tabs[1].remote.as_ref().expect("a linked tab").client_request_id.clone();
    assert!(!request_id.is_empty());
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("term-tabs-col")), "the strip names the open terminals");
    let local = by_key(&elements, "term-tab-local");
    assert_eq!(local.label.as_deref(), Some("awui"));
    let linked = elements.iter().find(|e| e.key.as_deref() == Some("term-tab-computer:lab00002:/home/lab/awui")).expect("the linked tab");
    assert_eq!(linked.label.as_deref(), Some("Lab (on Lab)"));
    // Switching re-points the pane; the linked tab keeps its stable open id across the round trip.
    rt.click_by_role("button", "awui");
    rt.frame(0.0);
    assert_eq!(rt.state.term.active_key, "local");
    rt.click_by_role("button", "Lab (on Lab)");
    rt.frame(0.0);
    assert_eq!(rt.state.term.active_key, remote_key);
    assert_eq!(rt.state.term.tabs[1].remote.as_ref().expect("a linked tab").client_request_id, request_id);
    // Opening the same computer and folder again forwards the existing tab instead of doubling it.
    rt.update(|s, _| {
        s.term_show_tab("local".into());
        s.term.folder_for = Some("lab00002".into());
        s.term.folder = rune::TextEdit::new("/home/lab/awui");
        s.term_open_computer();
    });
    assert_eq!(rt.state.term.tabs.len(), 2);
    assert_eq!(rt.state.term.active_key, remote_key);
    // A failed terminal offers Retry in the head; pressing it reopens this tab (same open id) and clears the failure.
    rt.update(|s, _| s.term.error = Some("The terminal could not connect".into()));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Retry terminal")));
    rt.click_by_role("button", "Retry terminal");
    rt.frame(0.0);
    assert_eq!(rt.state.term.error, None);
    assert_eq!(rt.state.term.active_key, remote_key);
    assert_eq!(rt.state.term.tabs[1].remote.as_ref().expect("a linked tab").client_request_id, request_id);
    // Escape closes the menu (and its folder form) without touching the shell or the tabs.
    rt.click_by_role("button", "New terminal on\u{2026}");
    rt.frame(0.0);
    assert!(rt.state.term.menu_open);
    rt.click("term-focus");
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(0.0);
    assert!(!rt.state.term.menu_open, "escape closes the menu");
    assert_eq!(rt.state.term.tabs.len(), 2);
}
