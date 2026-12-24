//! Behavior proofs for the remaining Settings sections: real HTTP through `awui_client` (one-shot
//! loopback fixtures asserting exact requests and bodies) and real Rune clicks and keys.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use awui_client::ComputersResponse;
use rune::{Key, KeyEvent, Mods};

use super::*;

fn request(socket: &mut TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split])
            .lines()
            .find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
        break split + len;
    };
    while input.len() < end {
        let count = socket.read(&mut chunk).unwrap();
        input.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

fn write_json(socket: &mut TcpStream, status: u16, body: &str) {
    write!(socket, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

/// The JSON body of a recorded request, split from its head, for exact request/body assertions.
fn json_body(text: &str) -> serde_json::Value {
    let (head, body) = text.split_once("\r\n\r\n").expect("a request has a head and a body");
    assert!(head.starts_with("POST ") || head.starts_with("PUT ") || head.starts_with("PATCH ") || head.starts_with("DELETE "), "a body follows only a writing method: {head}");
    serde_json::from_str(body).unwrap_or_else(|error| panic!("body is JSON ({error}): {body}"))
}

/// A window with a server session whose action client points at `base`. No stream is started.
fn window(base: &str) -> State {
    let mut s = State::new();
    s.session = Some(session::Session::recorded(base, "chat", serde_json::json!({
        "chatId":"chat","harnessId":"fake","status":"idle","title":"live","items":[],"pending":[],"queue":{"steering":[],"followUp":{}},
        "config":{},"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"},
    })));
    s.apply_session();
    // The boot Settings read is not part of these fixtures: each test names its own requests.
    s.settings_kicked = true;
    // Background reads a chat window starts (GitHub status, Active work) are not part of these fixtures.
    let (status, _) = github_ui::sample();
    s.github.status = Some(status);
    s.work_chat = Some("chat".into());
    s.work_at = millis_now();
    s.ctx_open = false;
    s
}

/// Open a section with the sample draft and no server read (the caller owns any HTTP its section does).
fn open_at(s: &mut State, key: &str) {
    s.settings.open = true;
    s.settings.section = settings_ui::section_at(key);
    if key != "computers" && key != "invites" && s.settings.draft.is_none() {
        s.settings.draft = Some(settings_ui::sample_draft());
        s.settings.reseed();
    } else if s.settings.draft.is_none() {
        s.settings.draft = Some(settings_ui::sample_draft());
        s.settings.reseed();
    }
}

/// Drive frames until the condition holds (a worker thread's reply lands through poll).
fn wait(rt: &mut rune::Runtime<State>, what: &str, done: impl Fn(&State) -> bool) {
    for _ in 0..3000 {
        if done(&rt.state) {
            return;
        }
        rt.frame(0.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("timed out waiting for {what}");
}

/// A headless window that runs the app's own poll each frame, so worker-thread replies land.
fn runtime(s: State) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt
}

/// Scroll a long section's control into the settings pane before clicking it (the web's room is 570 at 800 high).
fn scroll_to(rt: &mut rune::Runtime<State>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", key.to_string()));
    rt.frame(0.1);
}

fn key_text(words: &str) -> KeyEvent {
    KeyEvent { key: Key::Text(words.into()), mods: Mods::default() }
}

fn key(k: Key) -> KeyEvent {
    KeyEvent { key: k, mods: Mods::default() }
}

const GRANTS_JSON: &str = r#"["chat.read","chat.write","chat.approve","settings.manage","workspaces.manage","routines.manage","boards.manage"]"#;

#[test]
fn invitations_create_shows_the_link_once_and_revoke_removes_the_row() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        // 1. The section's read.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/invites HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, &format!(r#"{{"invites":[],"all":{GRANTS_JSON}}}"#));
        // 2. Create: one name and its grants, trimmed.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/invites HTTP/1.1\r\n"), "{text}");
        assert_eq!(json_body(&text), serde_json::json!({ "name": "Phone", "grants": ["chat.read"] }));
        write_json(
            &mut socket,
            201,
            r#"{"invite":{"id":"inv1","name":"Phone","grants":["chat.read"],"createdAt":1},"secret":"hidden","url":"/login?invite=inv1&key=hidden"}"#,
        );
        // 3. The list again, now holding it.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/invites HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, &format!(r#"{{"invites":[{{"id":"inv1","name":"Phone","grants":["chat.read"],"createdAt":1}}],"all":{GRANTS_JSON}}}"#));
        // 4. Revoke, then the list again empty.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("DELETE /api/invites/inv1 HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, r#"{"ok":true}"#);
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/invites HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, &format!(r#"{{"invites":[],"all":{GRANTS_JSON}}}"#));
    });
    let mut s = window(&base);
    open_at(&mut s, "invites");
    settings_ui::section_opened(&mut s);
    let mut rt = runtime(s);
    wait(&mut rt, "invitations read", |s| s.invitations.loaded && !s.invitations.busy);
    rt.frame(0.0);
    // The web's default tick (Read chats) draws checked, and Create starts disabled.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("invite-grant-chat.read")));
    assert_eq!(rt.state.invitations.picked, vec!["chat.read".to_string()]);
    rt.click("invite-name");
    rt.key(key_text("  Phone  "));
    rt.frame(0.0);
    assert_eq!(rt.state.invitations.name.text, "  Phone  ");
    rt.click("invite-create");
    wait(&mut rt, "invite created and list refreshed", |s| s.invitations.issued.is_some() && !s.invitations.busy && s.invitations.list.as_ref().is_some_and(|l| l.invites.len() == 1));
    rt.frame(0.0);
    let issued = rt.state.invitations.issued.clone().unwrap();
    assert_eq!(issued, format!("{base}/login?invite=inv1&key=hidden"), "the path is absolute for this server");
    assert!(rt.state.invitations.name.text.is_empty(), "the field clears after a create");
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("This link is shown once"))));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some(issued.as_str())), "the one-time link is on screen");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("invite-inv1")));
    // Revoke it.
    rt.click("invite-revoke-inv1");
    wait(&mut rt, "invite revoked and list refreshed", |s| !s.invitations.busy && s.invitations.list.as_ref().is_some_and(|l| l.invites.is_empty()));
    rt.frame(0.0);
    rt.frame(0.3);
    let elements = rt.elements();
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("invite-inv1") || e.exiting), "the revoked row leaves the tree");
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("None issued."))));
    server.join().unwrap();
}

#[test]
fn a_failed_invite_create_keeps_the_typed_name_and_shows_the_refusal() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = request(&mut socket);
        write_json(&mut socket, 200, &format!(r#"{{"invites":[],"all":{GRANTS_JSON}}}"#));
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/invites HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 400, r#"{"code":"invalid_request","error":"name: must be 1-80 characters"}"#);
    });
    let mut s = window(&base);
    open_at(&mut s, "invites");
    settings_ui::section_opened(&mut s);
    let mut rt = runtime(s);
    wait(&mut rt, "invitations read", |s| s.invitations.loaded && !s.invitations.busy);
    rt.frame(0.0);
    rt.click("invite-name");
    rt.key(key_text("Phone"));
    rt.frame(0.0);
    rt.click("invite-create");
    wait(&mut rt, "create refusal", |s| s.invitations.error.is_some() && !s.invitations.busy);
    rt.frame(0.0);
    assert_eq!(rt.state.invitations.name.text, "Phone", "a refusal keeps what was typed");
    assert!(rt.state.invitations.issued.is_none());
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("name: must be 1-80 characters")));
    server.join().unwrap();
}

#[test]
fn shared_profiles_add_edit_and_save_as_the_whole_list() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut saved = settings_ui::sample_draft().view().server;
    saved.values.agent_profiles = vec![serde_json::json!({ "name": "reviewer", "harness": "omp", "model": "acme/mini" })];
    let response = serde_json::to_string(&saved).unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("PUT /api/settings HTTP/1.1\r\n"), "{text}");
        assert_eq!(
            json_body(&text),
            serde_json::json!({ "agentProfiles": [{ "name": "reviewer", "harness": "omp", "model": "acme/mini" }] }),
            "Save sends only the changed key, as the whole replaced list with empty optionals left out"
        );
        write_json(&mut socket, 200, &response);
    });
    let mut s = window(&base);
    open_at(&mut s, "agents");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    // The sample's baseline is the server's answer here, so the first edit is the only change.
    let mut baseline = s.settings.draft.as_ref().unwrap().view().server;
    baseline.values.agent_profiles = Vec::new();
    s.settings.draft.as_mut().unwrap().saved(baseline, None);
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Shared agent profiles")));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("None yet.")));
    scroll_to(&mut rt, "profile-add");
    rt.click("profile-add");
    rt.frame(0.0);
    scroll_to(&mut rt, "profile-0-name");
    rt.click("profile-0-name");
    rt.key(key_text("reviewer"));
    rt.frame(0.0);
    scroll_to(&mut rt, "profile-0-harness");
    rt.click("profile-0-harness");
    rt.key(key_text("omp"));
    rt.frame(0.0);
    scroll_to(&mut rt, "profile-0-model");
    rt.click("profile-0-model");
    rt.key(key_text("acme/mini"));
    rt.frame(0.0);
    let patch = rt.state.settings.draft.as_ref().unwrap().patch();
    assert_eq!(patch, serde_json::json!({ "agentProfiles": [{ "name": "reviewer", "harness": "omp", "model": "acme/mini" }] }));
    rt.click("save-button");
    wait(&mut rt, "profile save", |s| s.settings.saved && !s.settings.saving);
    assert_eq!(rt.state.settings.profiles.len(), 1);
    assert_eq!(rt.state.settings.profiles[0].name.text, "reviewer");
    server.join().unwrap();
}

#[test]
fn duplicate_profile_names_block_save_with_the_browsers_words() {
    let mut s = State::new();
    open_at(&mut s, "agents");
    s.settings.draft.as_mut().unwrap().values.agent_profiles = vec![
        serde_json::json!({ "name": "reviewer", "harness": "omp" }),
        serde_json::json!({ "name": " Reviewer ", "harness": "claude" }),
    ];
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Two shared profiles share a name.")));
    rt.click("save-button");
    rt.frame(0.0);
    assert!(!rt.state.settings.saving && !rt.state.settings.saved, "Save stays blocked until the name is fixed");
}

#[test]
fn the_desktop_section_switches_background_running_through_the_settings_patch() {
    let mut s = State::new();
    open_at(&mut s, "desktop");
    let mut rt = runtime(s);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Desktop app")));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Keep running in the background")));
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("switch-Keep running in the background")));
    assert!(rt.state.settings.draft.as_ref().unwrap().values.desktop_background, "the sample starts on, like the server default");
    rt.click("switch-Keep running in the background");
    rt.frame(0.0);
    assert!(!rt.state.settings.draft.as_ref().unwrap().values.desktop_background);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().patch(), serde_json::json!({ "desktopBackground": false }));
}

#[test]
fn ask_first_approvals_answer_through_the_owner_route_and_drop_the_row() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut cleared: ComputersResponse = fixture::computers();
    cleared.approvals.clear();
    let cleared_json = serde_json::to_string(&cleared).unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/computers/requests/ask-1/approve HTTP/1.1\r\n"), "{text}");
        assert_eq!(json_body(&text), serde_json::json!({}));
        write_json(&mut socket, 200, r#"{"ok":true}"#);
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/computers HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, &cleared_json);
    });
    let mut s = window(&base);
    open_at(&mut s, "computers");
    let mut data = fixture::computers();
    data.approvals = vec![awui_client::PendingApproval {
        id: "ask-1".into(),
        computer: Some("Laptop".into()),
        summary: Some("run a command".into()),
        expires_at: Some(crate::wall_ms() as i64 + 600_000),
        ..Default::default()
    }];
    s.computers.data = Some(data);
    let mut rt = runtime(s);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Ask-first approvals")));
    assert!(elements.iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Laptop: run a command · "))));
    // The web-sized 570 px room puts the approval below the fold at 1280x800.
    scroll_to(&mut rt, "approval-ask-1-approve");
    rt.click("approval-ask-1-approve");
    wait(&mut rt, "approval answered and list reloaded", |s| s.computers.data.as_ref().is_some_and(|d| d.approvals.is_empty()) && !s.computers.busy);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Nothing is asking.")));
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("approval-ask-1") || e.exiting), "the answered approval leaves");
    server.join().unwrap();
}

#[test]
fn ask_first_approvals_deny_uses_the_decline_route() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let cleared: ComputersResponse = {
        let mut data = fixture::computers();
        data.approvals.clear();
        data
    };
    let cleared_json = serde_json::to_string(&cleared).unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/computers/requests/ask-9/decline HTTP/1.1\r\n"), "{text}");
        write_json(&mut socket, 200, r#"{"ok":true}"#);
        let (mut socket, _) = listener.accept().unwrap();
        let _ = request(&mut socket);
        write_json(&mut socket, 200, &cleared_json);
    });
    let mut s = window(&base);
    open_at(&mut s, "computers");
    let mut data = fixture::computers();
    data.approvals = vec![awui_client::PendingApproval { id: "ask-9".into(), capability: Some("terminal".into()), ..Default::default() }];
    s.computers.data = Some(data);
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("A linked computer: terminal")));
    scroll_to(&mut rt, "approval-ask-9-deny");
    rt.click("approval-ask-9-deny");
    wait(&mut rt, "approval denied", |s| s.computers.data.as_ref().is_some_and(|d| d.approvals.is_empty()) && !s.computers.busy);
    server.join().unwrap();
}

#[test]
fn settings_search_matches_row_words_jumps_to_the_first_section_and_hides_other_rows() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = settings_ui::section_at("look");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.click("settings-search");
    rt.key(key_text("port"));
    rt.frame(0.0);
    // "Port" is a Network row; the open Appearance section holds no match, so the pane jumps there.
    assert_eq!(rt.state.settings.section, settings_ui::section_at("network"));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("section-network")));
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("section-look")));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Port")), "the matching row stays");
    assert!(elements.iter().all(|e| e.text.as_deref() != Some("Address")), "a non-matching row of the open section hides");
    // A section's own name keeps all of its rows.
    rt.update(|s, _| {
        s.settings.search = TextEdit::new("appearance");
        settings_ui::search_changed(s);
    });
    rt.frame(0.0);
    rt.frame(0.5);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("look"));
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("Font")), "a name match shows every row of the section");
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("section-look")));
    // Nothing matches: the rail says so and stays open.
    rt.update(|s, _| {
        s.settings.search = TextEdit::new("no-such-setting");
        settings_ui::search_changed(s);
    });
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Nothing matches"))));
    rt.click("settings-search");
    rt.key(key(Key::Escape));
    rt.frame(0.0);
    assert!(rt.state.settings.search.text.is_empty());
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-network")));
}

#[test]
fn a_search_keeps_the_sections_that_build_their_own_body() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.click("settings-search");
    rt.key(key_text("ask-first approvals"));
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.key.as_deref() == Some("section-computers")), "the Computers section keeps its row words");
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("section-look")));
}

#[test]
fn the_settings_rail_arrows_open_sections_as_they_move_and_wrap() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = settings_ui::section_at("device");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.click("settings-search");
    rt.key(key(Key::Tab));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.focused && e.role == "tab"), "Tab reaches the rail's roving group");
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("look"), "ArrowDown opens the next section as it moves, as the web's tab list does");
    rt.key(key(Key::Up));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("device"), "ArrowUp opens the previous section");
    rt.key(key(Key::End));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("invites"), "End opens the last section");
    rt.key(key(Key::Down));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("device"), "ArrowDown at the end wraps to the first section");
    rt.key(key(Key::Home));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("device"));
}

/// The entering section's opacity and top edge, for the swap's motion proof.
fn section_pose(rt: &rune::Runtime<State>, key: &str) -> (f32, f32) {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(&format!("settings-section-{key}")) && !e.exiting)
        .map(|e| (e.opacity, e.rect[1]))
        .expect("the section is in the tree")
}

#[test]
fn the_detail_swap_glides_on_the_spring_and_reduce_motion_lands_it_whole() {
    // Motion on: the arriving section starts displaced and glides into place on the spring.
    let mut s = State::new();
    open_at(&mut s, "look");
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.click_by_role("tab", "Layout");
    rt.frame(0.0);
    let (start_opacity, start_y) = section_pose(&rt, "layout");
    for _ in 0..45 {
        rt.frame(1.0 / 60.0);
    }
    let (settled_opacity, settled_y) = section_pose(&rt, "layout");
    assert!(settled_opacity >= 0.999, "the section settles at full opacity ({settled_opacity})");
    assert!((start_y - settled_y).abs() > 0.5, "the arriving section starts displaced and glides down ({start_y} vs {settled_y}, start opacity {start_opacity})");
    // Reduce Motion: Rune turns the spring slide into its short fade and lands the section in place.
    let mut s = State::new();
    open_at(&mut s, "look");
    s.reduced = true;
    let mut rt = runtime(s);
    rt.frame(0.0);
    rt.click_by_role("tab", "Layout");
    rt.frame(0.0);
    let (landed_opacity, landed_y) = section_pose(&rt, "layout");
    for _ in 0..15 {
        rt.frame(1.0 / 60.0);
    }
    let (after_opacity, rest_y) = section_pose(&rt, "layout");
    assert!((landed_y - rest_y).abs() <= 0.5, "Reduce Motion drops the glide: the section is already in place ({landed_y} vs {rest_y}, landed opacity {landed_opacity})");
    assert!(after_opacity >= 0.999, "the reduced fade settles quickly ({after_opacity}, landed {landed_opacity})");
}

/// P15: a phone opens on the list, a section opens the detail, and Sections returns to the list
/// with the same section still chosen (the web's `detail` state machine).
#[test]
fn the_phone_switches_list_and_detail_and_back_keeps_the_open_section() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.detail = false;
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("settings-rail")), "the list is the only pane");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("settings-pane")), "no detail before a section is chosen");
    rt.click_by_role("tab", "Appearance");
    rt.frame(0.0);
    assert!(rt.state.settings.detail);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("look"));
    assert!(rt.elements().iter().filter(|e| !e.exiting).all(|e| e.key.as_deref() != Some("settings-rail")), "the detail replaces the list");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("settings-back")), "the way back is drawn");
    rt.click("settings-back");
    rt.frame(0.0);
    assert!(!rt.state.settings.detail);
    assert_eq!(rt.state.settings.section, settings_ui::section_at("look"), "Back keeps the open section's row marked in the list");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("settings-rail")));
}

/// P15: a search typed on the phone returns to the list, exactly as the web's `setDetail(false)`.
#[test]
fn a_phone_search_returns_to_the_list() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = settings_ui::section_at("look");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = rune::Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("settings-back");
    rt.frame(0.0);
    rt.click("settings-search");
    rt.key(key_text("port"));
    rt.frame(0.0);
    assert!(!rt.state.settings.detail, "typing returns to the list");
    assert_eq!(rt.state.settings.section, settings_ui::section_at("network"), "the first matching section is chosen for the next tap");
    rt.click_by_role("tab", "Network and sign-in");
    rt.frame(0.0);
    assert!(rt.state.settings.detail);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Port")), "the match is there to edit");
}

/// P15: a resize across the 640 breakpoint keeps the draft's unsaved edits and the open section
/// (the web keeps one dialog and one form while its grid changes, never a second copy).
#[test]
fn a_resize_keeps_unsaved_edits_and_the_open_section() {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = settings_ui::section_at("network");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    scroll_to(&mut rt, "field-username");
    let before = rt.elements().iter().find(|e| e.key.as_deref() == Some("settings-pane")).expect("pane").rect;
    assert!(before[3] > 0.0, "the pane scrolled without leaving the room");
    rt.update(|s, _| {
        s.settings.fields.username = TextEdit::new("studio");
        settings_ui::sync(s);
    });
    assert!(rt.state.settings.draft.as_ref().is_some_and(|d| d.dirty()), "the typed username is unsaved");
    let mut small = rune::Runtime::new(rt.state, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    small.frame(0.0);
    assert_eq!(small.state.settings.fields.username.text, "studio", "the edit buffer survives the resize");
    assert!(small.state.settings.draft.as_ref().is_some_and(|d| d.dirty()), "still unsaved on the phone");
    assert_eq!(small.state.settings.section, settings_ui::section_at("network"));
    assert!(small.state.settings.detail, "a desktop section becomes the phone's detail");
    assert!(small.elements().iter().any(|e| e.key.as_deref() == Some("settings-back")), "and the way back exists");
    let mut wide = rune::Runtime::new(small.state, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    wide.frame(0.0);
    assert!(wide.elements().iter().any(|e| e.key.as_deref() == Some("settings-rail") && e.rect[2] > 200.0), "the text rail returns");
    assert_eq!(wide.state.settings.fields.username.text, "studio");
    assert!(wide.state.settings.draft.as_ref().is_some_and(|d| d.dirty()), "and the draft still wants a Save");
}
