//! Runtime proof for Settings → Agents, ACP agents and the Awui harness: a real Rune `Runtime` presses
//! the rows' own controls, and one loopback HTTP fixture per request asserts the exact line, method and
//! JSON body `awui-client` sent. Nothing here reads a harness config, a credential or the developer's
//! server: each fixture is a local socket that answers one scripted request.

use std::io::Write;
use std::time::Duration;

use rune::Runtime;
use serde_json::{json, Value};

use crate::settings_ui;
use crate::State;

fn session_at(base: &str) -> awui_view::session::Session {
    awui_view::session::Session::recorded(base, "settings-runtime", json!({
        "chatId": "settings-runtime", "harnessId": "fake", "status": "idle", "title": "Settings",
        "items": [], "pending": [], "capabilities": {}, "config": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    }))
}

fn settings_state(base: &str) -> State {
    let mut s = State::new();
    s.settings.open = true;
    // The boot look read is not this test's subject and would consume the one request the fixture answers.
    s.settings_kicked = true;
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    s.session = Some(session_at(base));
    s
}

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    // The window's own update loop; without it no worker's answer and no click's channel is polled.
    rt.poll = Some(crate::poll);
    rt
}


/// Drive frames until `ready` holds, so the dialog's worker thread lands before the test reads it.
fn wait(rt: &mut Runtime<State>, ready: impl Fn(&State) -> bool) {
    for step in 0..3000 {
        if ready(&rt.state) {
            return;
        }
        rt.frame(step as f64 / 60.0);
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the worker's answer did not land");
}

fn body_of(request: &str) -> Value {
    let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
    serde_json::from_str(body).unwrap_or_else(|error| panic!("a JSON request body: {error}\n{request}"))
}

fn reply(socket: &mut std::net::TcpStream, body: &Value) {
    let text = body.to_string();
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
}

/// Accept requests until this fixture's own one arrives. The window's other startup reads (a chat's
/// tasks, the workspace's GitHub state) get a plain 404; this test asserts nothing about them.
fn serve(listener: std::net::TcpListener, target: &'static str, answer: impl FnOnce(&str) -> Value + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || loop {
        let (mut socket, _) = listener.accept().unwrap();
        let request = crate::tests::request(&mut socket);
        if request.starts_with(target) {
            let body = answer(&request);
            reply(&mut socket, &body);
            return;
        }
        let text = json!({"error": "not this fixture's route", "code": "fixture"}).to_string();
        write!(socket, "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
    })
}

fn fixture_listener() -> (std::net::TcpListener, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

#[test]
fn the_agent_list_moves_rows_names_its_default_and_keeps_one_agent_on() {
    let mut rt = runtime(settings_state("http://127.0.0.1:1"));
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("agents"));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("agent-pi-default")), "the first harness on and available says it is where awui starts");

    rt.click("agent-claude-grip");
    rt.key(rune::KeyEvent { key: rune::Key::Up, mods: rune::Mods::default() });
    rt.frame(0.0);
    let presented = rt.presented("agent-claude-row").expect("moved row painted").0;
    let laid = rt.elements().iter().find(|e| e.key.as_deref() == Some("agent-claude-row")).unwrap().rect;
    assert!((presented[1] - laid[1]).abs() < 0.01, "a keyboard reorder is already in its new slot: {presented:?} vs {laid:?}");
    let draft = rt.state.settings.draft.as_ref().unwrap();
    let ids: Vec<String> = draft.view().harnesses.iter().map(|row| row.id.clone()).collect();
    assert_eq!(&ids[..3], ["pi", "claude", "omp"]);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("agent-default-order")), "a custom order offers the way back");
    // The web-sized 570 px room puts the default-order pill below the fold at 1280x800.
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-default-order".to_string()));
    rt.frame(1.0 / 60.0);
    rt.click("agent-default-order");
    rt.frame(0.0);
    assert!(rt.state.settings.draft.as_ref().unwrap().patch().get("harnessOrder").is_none());

    // Leave exactly one agent on: pi, the first row. Its switch is read-only, so a press changes nothing.
    rt.update(|s, _| {
        let ids: Vec<String> = s.settings.draft.as_ref().unwrap().view().harnesses.iter().map(|row| row.id.clone()).collect();
        for id in ids.iter().skip(1) {
            s.settings.draft.as_mut().unwrap().set_harness_enabled(id, false);
        }
    });
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-pi-switch".to_string()));
    rt.frame(1.0 / 60.0);
    rt.click("agent-pi-switch");
    rt.frame(0.0);
    let pi = rt.state.settings.draft.as_ref().unwrap().view().harnesses.into_iter().find(|row| row.id == "pi").unwrap();
    assert!(pi.enabled, "the last on cannot be turned off");
    assert!(!rt.elements().into_iter().find(|element| element.key.as_deref() == Some("agent-pi-switch")).expect("last switch drawn").focusable, "the last enabled switch cannot be focused");

    // The check interval is the form's own draft value, saved as a number.
    rt.update(|s, _| {
        s.settings.draft.as_mut().unwrap().set_harness_enabled("omp", true);
    });
    rt.update(|s, _| { s.settings.fields.check_minutes = rune::TextEdit::new(""); });
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-check-minutes".to_string()));
    rt.frame(1.0 / 60.0);
    rt.click("agent-check-minutes");
    rt.key(rune::KeyEvent { key: rune::Key::Text("15".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    let draft = rt.state.settings.draft.as_ref().unwrap();
    assert_eq!(draft.harness_check_minutes, "15");
    assert_eq!(draft.patch()["harnessCheckMinutes"], json!(15));
}

#[test]
fn harness_rows_are_inset_wells_with_keyboard_grips_and_a_cancellable_drag() {
    let mut rt = runtime(settings_state("http://127.0.0.1:1"));
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("agents"));
    rt.frame(0.0);
    rt.frame(0.0);
    let by_key = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn")).rect;
    let ordered: Vec<String> = rt.state.settings.draft.as_ref().unwrap().view().harnesses.iter().take(2).map(|row| row.id.clone()).collect();
    let first = by_key(&format!("agent-{}-row", ordered[0]));
    let second = by_key(&format!("agent-{}-row", ordered[1]));
    assert!((second[1] - (first[1] + first[3]) - 4.0).abs() < 1.0, "separated inset wells: {first:?} {second:?}");
    assert!(first[0] > by_key("agent-list-row")[0] + 12.0, "the list is inset in its form row");
    assert_eq!(&by_key("agent-pi-grip")[2..], &[24.0, 36.0]);
    assert_eq!(&by_key("agent-pi-check")[2..], &[32.0, 32.0]);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.starts_with("The harnesses awui offers"))), "the full web introduction stays above the list");

    let before: Vec<String> = rt.state.settings.draft.as_ref().unwrap().view().harnesses.iter().map(|row| row.id.clone()).collect();
    let grip = by_key("agent-claude-grip");
    let first_grip = by_key("agent-pi-grip");
    let (x, y) = (grip[0] + grip[2] / 2.0, grip[1] + grip[3] / 2.0);
    let drag_y = first_grip[1] + first_grip[3] / 2.0 - 1.0;
    let lift = |rt: &mut Runtime<State>| { rt.pointer_down(x, y); rt.pointer_move(x, drag_y); rt.frame(0.0); };
    lift(&mut rt);
    assert_eq!(rt.state.agent_drag.as_ref().map(|drag| drag.to), Some(0));
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.pointer_up(x, drag_y);
    rt.frame(0.0);
    let after: Vec<String> = rt.state.settings.draft.as_ref().unwrap().view().harnesses.iter().map(|row| row.id.clone()).collect();
    assert_eq!(after, before, "Escape releases without changing the order");

    lift(&mut rt);
    rt.pointer_up(x, drag_y);
    rt.frame(0.0);
    let after: Vec<String> = rt.state.settings.draft.as_ref().unwrap().view().harnesses.iter().map(|row| row.id.clone()).collect();
    assert_eq!(&after[..3], ["claude", "pi", "omp"], "a real pointer drag reorders the list");

    rt.click("agent-pi-grip");
    rt.key(rune::KeyEvent { key: rune::Key::End, mods: rune::Mods::default() });
    rt.frame(0.0);
    let after: Vec<String> = rt.state.settings.draft.as_ref().unwrap().view().harnesses.iter().map(|row| row.id.clone()).collect();
    assert_eq!(after.last().map(String::as_str), Some("pi"), "the grip reaches the web's End destination");

    // The web-sized 570 px settings room leaves the launch button below the fold at 1280x800.
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-pi-launch".to_string()));
    rt.frame(1.0 / 60.0);
    rt.click("agent-pi-launch");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("launch-pi")), "the inline editor opens in its own row");
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-pi-launch".to_string()));
    rt.frame(1.0 / 60.0);
    rt.click("agent-pi-launch");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.launch_open, None, "the gear also closes it");
}

#[test]
fn check_now_posts_the_harness_route_and_applies_its_answer() {
    let (listener, base) = fixture_listener();
    let server = serve(listener, "POST /api/harnesses/claude/check HTTP/1.1\r\n", |request| {
        assert!(request.ends_with("{}"), "Check again posts an empty JSON object: {request}");
        json!({
            "id": "claude", "displayName": "Claude Code", "available": true, "version": "9.9.9",
            "versionDetail": "Claude Code 9.9.9", "reason": null, "warnings": [],
            "capabilities": {}, "overrides": {}, "accent": "#808080"
        })
    });
    let mut rt = runtime(settings_state(&base));
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("agents"));
    rt.frame(0.0);
    rt.click("agent-claude-check");
    rt.frame(0.0);
    wait(&mut rt, |s| s.check_rx.is_none() && s.settings.checking.is_none());
    server.join().unwrap();
    assert!(rt.state.settings.check_error.is_none());
    let claude = rt.state.settings.draft.as_ref().unwrap().view().harnesses.into_iter().find(|row| row.id == "claude").unwrap();
    assert_eq!(claude.detail, "9.9.9", "the row takes the server's fresh verdict");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("9.9.9")));
}

#[test]
fn save_sends_the_order_the_switch_and_the_check_minutes_as_the_web_does() {
    let order = json!(["omp", "pi", "claude"]);
    let mut response = serde_json::to_value(settings_ui::sample_draft().view().server).unwrap();
    response["values"]["harnessOrder"] = order.clone();
    response["values"]["harnessesOff"] = json!(["claude"]);
    response["values"]["harnessCheckMinutes"] = json!(15);
    let expected_body = json!({ "harnessOrder": order, "harnessesOff": ["claude"], "harnessCheckMinutes": 15 });
    let (listener, base) = fixture_listener();
    let server = serve(listener, "PUT /api/settings HTTP/1.1\r\n", move |request| {
        assert_eq!(body_of(request), expected_body, "only the changed agent keys, in the web's shape");
        response
    });
    let mut s = settings_state(&base);
    s.settings.draft = Some(settings_ui::sample_draft_with(3));
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("agents"));
    rt.frame(0.0);
    rt.click("agent-omp-grip");
    rt.key(rune::KeyEvent { key: rune::Key::Up, mods: rune::Mods::default() });
    rt.click("agent-claude-switch");
    rt.update(|s, _| {
        s.settings.fields.check_minutes = rune::TextEdit::new("15");
        settings_ui::sync(s);
    });
    rt.frame(0.0);
    assert!(rt.state.settings.dirty());
    rt.click("save-button");
    rt.frame(0.0);
    wait(&mut rt, |s| s.settings_rx.is_none() && !s.settings.saving);
    server.join().unwrap();
    assert!(rt.state.settings.refusal.is_none());
    assert!(rt.state.settings.saved);
    let draft = rt.state.settings.draft.as_ref().unwrap();
    assert_eq!(draft.harness_check_minutes, "15");
    assert_eq!(draft.values.harness_order, ["omp", "pi", "claude"]);
    assert_eq!(draft.values.harnesses_off, ["claude"]);
}

#[test]
fn the_add_form_reads_the_registry_and_a_registry_entry_saves_as_an_acp_patch() {
    let (listener, base) = fixture_listener();
    let registry = serve(listener, "GET /api/settings/acp/registry HTTP/1.1\r\n", |_request| json!({
        "source": "live", "fetchedAt": "2026-12-14T09:00:00.000Z",
        "agents": [{"id": "no-launch", "name": "No launch", "description": "Nothing here", "version": "0.0.1"},
                   {"id": "fast-agent", "name": "fast-agent", "description": "A small agent", "version": "0.10.66",
                    "launch": {"kind": "uvx", "command": "uvx", "args": ["fast-agent-acp"], "env": {"MODEL": "codex"}}}]
    }));
    let mut rt = runtime(settings_state(&base));
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("acp"));
    rt.frame(0.0);
    rt.click("acp-add");
    rt.frame(0.0);
    wait(&mut rt, |s| s.acp_rx.is_none() && !s.settings.acp.loading);
    registry.join().unwrap();
    assert!(rt.state.settings.acp.registry_error.is_none());
    rt.frame(0.0);
    let elements = rt.elements();
    let row = elements.iter().find(|e| e.key.as_deref() == Some("acp-registry-1")).expect("the registry row keeps its entry's index");
    assert_eq!(row.label.as_deref(), Some("Add fast-agent"));
    rt.click("acp-registry-1");
    rt.frame(0.0);
    rt.click("acp-add-continue");
    rt.frame(0.0);

    rt.click("acp-add-continue");
    rt.frame(0.0);
    rt.click("acp-add-confirm");
    rt.frame(0.0);
    let saved = crate::acp_ui::patch(&rt.state.settings.acp).expect("a reviewed agent is a change");
    assert_eq!(saved, json!([{
        "id": "fast-agent", "name": "fast-agent", "command": "uvx", "args": ["fast-agent-acp"],
        "env": {"MODEL": "codex"}, "authMethod": null
    }]));
    // The add form closes with its row in the list, and the row's own one-line command is what it starts.
    assert!(!rt.state.settings.acp.add_open);
    assert_eq!(rt.state.settings.acp.rows[0].line.text, "uvx fast-agent-acp");

    let mut response = serde_json::to_value(settings_ui::sample_draft().view().server).unwrap();
    response["values"]["acpAgents"] = json!([
        {"id": "fast-agent", "name": "fast-agent", "command": "uvx", "args": ["fast-agent-acp"], "envNames": ["MODEL"], "authMethod": null}
    ]);
    let (listener, base) = fixture_listener();
    let server = serve(listener, "PUT /api/settings HTTP/1.1\r\n", move |request| {
        assert_eq!(body_of(request), json!({"acpAgents": [{
            "id": "fast-agent", "name": "fast-agent", "command": "uvx", "args": ["fast-agent-acp"],
            "env": {"MODEL": "codex"}, "authMethod": null
        }]}));
        response
    });
    rt.update(|s, _| s.session = Some(session_at(&base)));
    rt.click("save-button");
    rt.frame(0.0);
    wait(&mut rt, |s| s.settings_rx.is_none() && !s.settings.saving);
    server.join().unwrap();
    assert!(rt.state.settings.saved);
    assert_eq!(rt.state.settings.acp.rows.len(), 1, "the saved document seeds the rows again");
}

#[test]
fn the_custom_command_line_never_expands_a_shell_and_blocks_save_when_it_cannot_parse() {
    let mut rt = runtime(settings_state("http://127.0.0.1:1"));
    rt.update(|s, _| {
        s.settings.section = crate::settings_ui::section_at("acp");
        s.settings.acp.add_open = true;
        s.settings.acp.add.name = rune::TextEdit::new("Antigravity");
        s.settings.acp.add.id = rune::TextEdit::new("agy");
        s.settings.acp.add.step = 2;
    });
    rt.frame(0.0);
    rt.click("acp-add-continue");
    rt.frame(0.0);
    rt.click("acp-new-line");
    rt.key(rune::KeyEvent { key: rune::Key::Text("agy acp --name \"a b\"".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    rt.click("acp-add-confirm");
    rt.frame(0.0);
    let added = rt.state.settings.acp.rows.last().expect("the custom row is added");
    assert_eq!(added.row().command, "agy");
    assert_eq!(added.row().args, "acp\n--name\na b", "quoted words stay one literal argument");
    assert_eq!(added.row().id, "agy");
    rt.update(|s, _| {
        let last = s.settings.acp.rows.len() - 1;
        s.settings.acp.rows[last].line = rune::TextEdit::new("agy acp | ssh host");
    });
    rt.frame(0.0);
    assert!(crate::acp_ui::issue(&rt.state.settings.acp).as_deref().unwrap().contains("Use one program"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("acp-issue")), "Save says why it waits");
    assert!(!rt.state.settings.dirty() || rt.state.settings.issue().is_some());
}

#[test]
fn the_awui_section_reads_redacted_providers_and_saves_a_typed_key_only() {
    let (listener, base) = fixture_listener();
    let read = serve(listener, "GET /api/awui/settings HTTP/1.1\r\n", |_request| json!({
        "providers": {"litellm": {"baseUrl": "http://127.0.0.1:4000/v1", "api": "openai-completions", "hasApiKey": true}},
        "shareAuth": false, "piLogin": true
    }));
    let mut rt = runtime(settings_state(&base));
    rt.update(|s, _| {
        s.harnesses = vec![crate::harness_fixture(true, "awui", "Awui")];
    });
    rt.frame(0.0);
    // The rail scrolls its fourteen rows; bring the last one into view before clicking it.
    rt.update(|_, tx| tx.scroll_into_view_in("settings-rail-list", "section-awui".to_string()));
    rt.frame(0.0);
    rt.click_by_role("tab", "Awui harness");
    rt.frame(0.0);
    wait(&mut rt, |s| s.awui_rx.is_none() && !s.settings.awui.busy);
    read.join().unwrap();
    rt.frame(0.0);
    assert!(rt.state.settings.awui.snapshot.is_some());
    assert_eq!(rt.state.settings.awui.rows.len(), 1);
    assert!(rt.state.settings.awui.rows[0].had_key);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("awui-provider-0-name")));
    assert!(!serde_json::to_string(&rt.state.settings.awui.snapshot).unwrap().contains("sk-"), "the read carries no key");
    rt.click("awui-bar-add");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.awui.rows.len(), 2, "the bar's Add provider appends a blank row");
    assert_eq!(rt.state.settings.awui.request_body()["providers"].as_object().unwrap().len(), 1, "a row without a name or URL is not sent");
    rt.click("awui-provider-1-remove");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.awui.rows.len(), 1, "Remove drops the row");

    rt.click("awui-provider-0-key");
    rt.key(rune::KeyEvent { key: rune::Key::Text("sk-new".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    let (listener, base) = fixture_listener();
    let save = serve(listener, "PUT /api/awui/settings HTTP/1.1\r\n", |request| {
        assert_eq!(body_of(request), json!({"providers": {"litellm": {
            "baseUrl": "http://127.0.0.1:4000/v1", "api": "openai-completions", "apiKey": "sk-new"
        }}}), "a typed key is sent and an unchanged share toggle is not");
        json!({
            "providers": {"litellm": {"baseUrl": "http://127.0.0.1:4000/v1", "api": "openai-completions", "hasApiKey": true}},
            "shareAuth": false, "piLogin": true
        })
    });
    rt.update(|s, _| s.session = Some(session_at(&base)));
    rt.click("awui-bar-save");
    rt.frame(0.0);
    wait(&mut rt, |s| s.awui_rx.is_none() && !s.settings.awui.busy);
    save.join().unwrap();
    assert!(rt.state.settings.awui.saved);
    assert!(rt.state.settings.awui.error.is_none());
    assert_eq!(rt.state.settings.awui.rows[0].api_key.text, "", "the answered snapshot forgets what was typed");
}

#[test]
fn a_read_only_environment_field_is_disabled_with_the_web_reason() {
    let mut response = settings_ui::sample_draft().view().server;
    response.env_overrides = vec!["host".into()];
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("access");
    s.settings.draft = Some(awui_view::settings::SettingsDraft::from_responses(response, &[]));
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("Set by the environment, so config.yml cannot change: host"))));
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("network"));
    rt.frame(0.0);
    // The host pills take no press once the environment owns the value.
    rt.click("host-pick-1");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.host.as_str(), "127.0.0.1");
}


#[test]
fn an_acp_record_edits_and_removes_as_a_whole_list_patch() {
    let mut s = settings_state("http://127.0.0.1:1");
    if let Some(draft) = s.settings.draft.as_mut() {
        draft.values.acp_agents = vec![
            serde_json::from_value(json!({"id": "gemini", "name": "Gemini CLI", "command": "gemini", "args": ["--acp"], "envNames": ["GEMINI_API_KEY"], "authMethod": null})).unwrap(),
        ];
    }
    s.settings.reseed();
    let mut rt = runtime(s);
    rt.update(|s, _| s.settings.section = crate::settings_ui::section_at("acp"));
    rt.frame(0.0);
    assert!(crate::acp_ui::patch(&rt.state.settings.acp).is_none(), "an untouched record is not a save");
    rt.click("acp-0-name");
    rt.key(rune::KeyEvent { key: rune::Key::Text(" X".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    let typed = rt.state.settings.acp.rows[0].name.text.clone();
    assert_ne!(typed, "Gemini CLI", "the name field edits the record");
    let edited = crate::acp_ui::patch(&rt.state.settings.acp).expect("an edit is a change");
    assert_eq!(edited[0]["name"], typed.as_str());
    assert_eq!(edited[0]["command"], "gemini", "editing the name leaves the literal command");
    rt.click("acp-0-remove");
    rt.frame(0.0);
    assert!(rt.state.settings.acp.rows.is_empty());
    assert_eq!(crate::acp_ui::patch(&rt.state.settings.acp).unwrap(), json!([]), "a removed record leaves the whole-list patch empty");
    assert!(rt.state.settings.dirty());
    assert!(rt.state.settings.issue().is_none());
}
