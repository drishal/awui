//! Runtime proof for CHAT-07b slice 3: the git lane, direnv row and harness status notice in
//! the stack (`GitStatusView.tsx`), and the panel they open — facts, grouped files, a file's
//! diff, and Stage all round-tripping to the server (`status-git` scenes seed the same state).

use rune::Runtime;

use crate::State;
use crate::git_panel_ui::{GitReply, Reading, poll, sample_reading};
use awui_view::island::Section;

fn any_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

fn texts(elements: &[rune::ElementInfo]) -> Vec<String> {
    elements.iter().filter_map(|e| e.text.clone()).collect()
}

fn state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.session = Some(crate::session::Session::recorded(base, "chat-a", serde_json::json!({
        "chatId": "chat-a", "sessionId": "fake:chat-a", "harnessId": "fake", "title": "Ship it", "status": "running",
        "extensionStatus": {"fake:status": "Provider temporarily unavailable — retrying in 69s"},
        "items": [
            {"kind": "user", "id": "u1", "text": "Ship it", "at": 1796703001000_u64},
            {"kind": "assistant", "id": "a1", "text": "Working on it.", "at": 1796703002000_u64},
        ],
        "pending": [],
    })));
    s.working = true;
    s.git_ui.reading = Some(sample_reading());
    s.git_ui.chat_id = "chat-a".into();
    s.git_ui.at = crate::wall_ms();
    s
}

/// The context panel's lane is about 250 px: its words shorten there and never run over each other.
#[test]
fn the_git_lane_in_the_context_panel_never_overlaps_its_words() {
    let mut s = state("http://127.0.0.1:4783/");
    s.status_place = awui_api::StatusPlace::Panel;
    s.ctx_open = true;
    if let Some(git) = s.git_ui.reading.as_mut().and_then(|reading| reading.status.as_mut()) {
        git.upstream = None;
        git.branch = Some("a-branch-with-quite-a-long-name".into());
    }
    let mut rt = Runtime::new(s, crate::view, (1400.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..4 { rt.frame(0.0); }
    let elements = rt.elements();
    let lane = elements.iter().find(|e| e.key.as_deref() == Some("git-row")).expect("the lane sits in the panel").rect;
    assert!(lane[2] < 320.0, "the panel's narrow lane: {lane:?}");
    assert!(!any_key(&elements, "git-sync"), "\"not pushed\" is left to the Git panel");
    let mut words: Vec<_> = elements.iter()
        .filter(|e| e.text.as_deref().is_some_and(|text| !text.is_empty()) && e.rect[1] >= lane[1] && e.rect[1] < lane[1] + lane[3] && e.rect[0] >= lane[0] && e.rect[0] < lane[0] + lane[2])
        .map(|e| (e.rect[0], e.rect[0] + e.rect[2], e.text.clone())).collect();
    words.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(words.len() >= 2, "{words:?}");
    assert!(words.windows(2).all(|pair| pair[0].1 <= pair[1].0 + 0.5) && words.iter().all(|word| word.1 <= lane[0] + lane[2]), "{words:?} in {lane:?}");
}

#[test]
fn the_island_shows_the_notice_direnv_and_the_git_panel() {
    let mut rt = Runtime::new(state("http://127.0.0.1:4783/"), crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    // The harness's status line, word for word, in the island's Activity.
    rt.update(|s, _| s.island.open_at(Section::Activity));
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "harness-status-card"));
    assert!(texts(&elements).iter().any(|text| text == "Provider temporarily unavailable — retrying in 69s"), "{:?}", texts(&elements));
    rt.update(|s, _| s.island.open_at(Section::Git));
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    // The direnv lane: its word, the .envrc's name, the check.
    assert!(any_key(&elements, "direnv-row"));
    assert!(texts.iter().any(|text| text == "direnv"));
    assert!(texts.iter().any(|text| text == ".envrc"));
    // The panel itself, with no lane to press first: branch, sync, counts, the tally.
    assert!(any_key(&elements, "git-panel-body") && !any_key(&elements, "git-row") && !any_key(&elements, "git-room"));
    assert!(texts.iter().any(|text| text == "rust"), "the branch: {texts:?}");
    assert!(texts.iter().any(|text| text.contains("2 ahead · 1 behind")), "sync: {texts:?}");
    assert!(texts.iter().any(|text| text == "+17"));
}

#[test]
fn a_loaded_environment_is_a_mark_in_the_branchs_pill_and_no_second_pill() {
    let mut s = state("http://127.0.0.1:4783/");
    crate::island_ui::scene_clean(&mut s, false);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    for _ in 0..4 { rt.frame(0.0); }
    let elements = rt.elements();
    let rect = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect;
    let (pill, mark) = (rect("island-pill"), rect("git-env"));
    assert!(mark[0] > pill[0] && mark[0] + mark[2] < pill[0] + pill[2], "{mark:?} in {pill:?}");
    assert!(!any_key(&elements, "island-bubble"));
}

#[test]
fn the_git_section_holds_facts_groups_and_file_rows() {
    let mut s = state("http://127.0.0.1:4783/");
    s.island.open_at(Section::Git);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    let texts = texts(&elements);
    assert!(any_key(&elements, "git-panel-body"), "status={:?}", rt.state.git_ui.status().map(|g| g.branch.clone()));
    for word in ["Branch", "Upstream", "Last commit", "Changes", "Stashes", "2 ahead · 1 behind"] {
        assert!(texts.iter().any(|text| text.contains(word)), "{word} in {texts:?}");
    }
    assert!(texts.iter().any(|text| text == "Staged 1"), "group heads: {texts:?}");
    assert!(texts.iter().any(|text| text == "Changed 1"));
    assert!(texts.iter().any(|text| text == "Untracked 1"));
    assert!(texts.iter().any(|text| text == "net.ts"));
    assert!(texts.iter().any(|text| text == "new-file.ts"));
    assert!(texts.iter().any(|text| text == "Commit 1"), "the commit button counts the staged: {texts:?}");
    assert!(texts.iter().any(|text| text == "Stage all"));
    assert!(texts.iter().any(|text| text == "Unstage all"));
    assert!(texts.iter().any(|text| text == "Unstage"), "a staged file offers Unstage");
    assert!(texts.iter().any(|text| text == "and 2 more files"));
}

fn fold_until(runtime: &mut Runtime<State>, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..200 {
        let mut changed = false;
        runtime.update(|s, tx| changed = poll(s, tx));
        runtime.frame(1.0 / 60.0);
        if done(&runtime.state) {
            return;
        }
        let _ = changed;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the worker's answer never landed");
}

#[test]
fn stage_all_posts_the_paths_then_refetches_the_reading() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        // 1. the stage write: the changed and untracked paths, in file order.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("POST /api/chats/chat-a/git/stage "), "{text}");
        let parsed: serde_json::Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(parsed, serde_json::json!({"paths": ["src/new-file.ts", "README.md"]}));
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        // 2. the refetch that follows it: a reading with everything staged.
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/chats/chat-a/git "), "{text}");
        let fresh = sample_reading();
        let mut status = serde_json::to_value(fresh.status.unwrap()).unwrap();
        status["counts"] = serde_json::json!({"staged": 3, "changed": 0, "untracked": 0, "conflicts": 0});
        let body = serde_json::json!({"status": status, "direnv": {"rcPath": "/projects/awui/.envrc", "blocked": false, "allowed": true}}).to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes()).unwrap();
    });
    let mut s = state(&base);
    s.island.open_at(Section::Git);
    // The section stands at once: nothing to wait for.
    s.reduced = true;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.click("git-stage-all");
    fold_until(&mut rt, |s| s.git_ui.status().is_some_and(|git| git.counts.staged == 3.0));
    let texts = texts(&rt.elements());
    assert!(texts.iter().any(|text| text == "Commit 3"), "the refetched tally redraws the panel: {texts:?}");
    server.join().unwrap();
}

#[test]
fn opening_a_file_fetches_its_diff_and_draws_the_lines() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let text = request(&mut socket);
        assert!(text.starts_with("GET /api/chats/chat-a/git/diff?path=src%2Fweb%2Fnet.ts&side=staged "), "{text}");
        let body = r#"{"diff":{"added":1,"removed":0,"lines":[{"kind":"add","line":3,"text":"const port = 4783;"}]},"note":null}"#;
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes()).unwrap();
    });
    let mut s = state(&base);
    s.island.open_at(Section::Git);
    // The section stands at once: nothing to wait for.
    s.reduced = true;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt.click("git-file-head-src/web/net.ts-staged");
    fold_until(&mut rt, |s| s.git_ui.diffs.values().any(|diff| diff.result.is_some()));
    let texts = texts(&rt.elements());
    assert!(texts.iter().any(|text| text.contains("const port = 4783;")), "the diff line draws: {texts:?}");
    server.join().unwrap();
}

#[test]
fn allowing_envrc_posts_to_the_project_then_uses_the_refreshed_state() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let text = request(&mut socket);
            if text.starts_with("POST /api/workspaces/ws/direnv-allow ") {
                let body = serde_json::json!({"id":"ws","name":"demo","path":"/projects/awui"}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            } else if text.starts_with("GET /api/chats/chat-a/git ") {
                let body = serde_json::json!({"status": null, "direnv": {"rcPath": "/projects/awui/.envrc", "blocked": false, "allowed": true}}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            } else {
                panic!("unexpected action: {text}");
            }
        }
    });
    let mut s = state(&base);
    s.session.as_mut().unwrap().value["workspace"] = serde_json::json!({"id":"ws","name":"demo","path":"/projects/awui"});
    s.git_ui.reading = Some(Reading { status: None, direnv: Some(awui_view::git_words::DirenvState { rc_path: Some("/projects/awui/.envrc".into()), blocked: true, allowed: Some(false) }) });
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("direnv-allow");
    assert!(rt.state.git_ui.direnv_busy);
    fold_until(&mut rt, |s| !s.git_ui.direnv_busy);
    rt.update(|s, _| s.island.open_at(Section::Git));
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(!any_key(&elements, "direnv-note"), "a confirmed approval no longer asks for consent");
    assert!(any_key(&elements, "direnv-row"), "the normal allowed lane follows");
    assert_eq!(rt.state.git_ui.reading.as_ref().unwrap().direnv.as_ref().unwrap().allowed, Some(true));
    worker.join().unwrap();
}

#[test]
fn a_direnv_refusal_keeps_the_warning_instead_of_claiming_approval() {
    let mut ui = crate::git_panel_ui::GitUi::default();
    ui.reading = Some(Reading { status: None, direnv: Some(awui_view::git_words::DirenvState { rc_path: Some("/projects/awui/.envrc".into()), blocked: true, allowed: Some(false) }) });
    ui.direnv_busy = true;
    assert!(ui.apply(0, GitReply::DirenvAllowed(Err("permission refused".into()))));
    assert!(!ui.direnv_busy && ui.direnv_error.as_deref() == Some("permission refused"));
    assert!(ui.reading.as_ref().unwrap().direnv.as_ref().unwrap().blocked, "a failed write never invents consent");
}

#[test]
fn a_blocked_direnv_offers_allow_and_a_no_write_dismiss() {
    let mut s = state("http://127.0.0.1:4783/");
    s.git_ui.reading = Some(Reading { status: sample_reading().status, direnv: Some(awui_view::git_words::DirenvState { rc_path: Some("/projects/awui/.envrc".into()), blocked: true, allowed: Some(false) }) });
    if let Some(session) = s.session.as_mut() {
        session.value["extensionStatus"] = serde_json::json!({});
    }
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "direnv-note"), "a blocked .envrc offers its explicit Allow action");
    assert!(!any_key(&elements, "harness-status-card"));
    assert!(any_key(&elements, "island-words-git"), "the island still names the branch");
    rt.click("direnv-dismiss");
    rt.frame(0.0);
    let dismissed = rt.elements();
    assert!(!any_key(&dismissed, "direnv-note"), "Dismiss hides the consent notice without requesting trust");
}

#[test]
fn a_reply_from_a_superseded_read_cannot_land() {
    // The sequence guard, at the state level: an older request's reading is dropped.
    let mut ui = crate::git_panel_ui::GitUi::default();
    ui.seq += 1;
    let fresh = sample_reading();
    assert!(!ui.apply(0, GitReply::Reading(Ok(fresh.clone()))));
    assert!(ui.reading.is_none());
    assert!(ui.apply(ui.seq, GitReply::Reading(Ok(fresh))));
    assert!(ui.reading.is_some());
}

fn request(socket: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split]).lines().find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
        break split + len;
    };
    while input.len() < end {
        let count = socket.read(&mut chunk).unwrap();
        input.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8(input[..end].to_vec()).unwrap()
}
