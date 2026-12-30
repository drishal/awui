//! Runtime proof for the Memory screen (`MemoryDialog.tsx`): chapters and status reads, server
//! search with its debounce and serial, in-place edits with Enter and Escape, refused edits,
//! delete with Undo from the toast, the add form, and Settings' draft patch. Drives the real
//! `Runtime` against a loopback fixture; prefs are in memory only.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use rune::{Key, KeyEvent, Mods};
use crate::*;

fn text(words: &str) -> KeyEvent { KeyEvent { key: Key::Text(words.into()), mods: Mods::default() } }

fn read_request(socket: &mut TcpStream) -> String {
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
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

fn respond(socket: &mut TcpStream, body: &str) {
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
}

fn listing() -> serde_json::Value {
    serde_json::json!({
        "chapters": [
            {"rel":"user/preferences.md","scope":"user","chapter":"preferences","title":"Preferences","summary":"How you work","sections":["Style"],"notes":2},
            {"rel":"projects/github-com-drishal-awui/decisions.md","scope":"project","project":"github-com-drishal-awui","chapter":"decisions","title":"Decisions","summary":"Choices","sections":["UI"],"notes":1}
        ],
        "appendices": [{"rel":"user/appendix/ui.md","scope":"user","summary":"UI check","date":"2026-12-25"}]
    })
}

fn chapter_text() -> serde_json::Value {
    serde_json::json!({"rel":"user/preferences.md","hash":"h","text":"# Preferences\n\n## Style\n- 2026-12-24 · Be concise\n- No filler\n\n## Environment\n- NixOS\n"})
}

/// One request the fixture answered, plus one optional held body for the late-search proof.
enum Mode {
    Normal,
    HoldFirstSearch(mpsc::Receiver<()>),
    RefuseEdit,
}

fn spawn_fake(mode: Mode) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let mode = std::sync::Arc::new(std::sync::Mutex::new(mode));
    let changes = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
    std::thread::spawn(move || loop {
        let (mut socket, _) = listener.accept().unwrap();
        let seen_tx = seen_tx.clone();
        let mode = mode.clone();
        let changes = changes.clone();
        std::thread::spawn(move || {
        let got = read_request(&mut socket);
        let head = got.lines().next().unwrap_or_default().to_string();
        let body = got.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
        if !head.contains("/events") && !head.contains("PUT /api/settings") { let _ = seen_tx.send(format!("{head}\n{body}")); }
        let mut held = None;
        {
            let mut guard = mode.lock().unwrap();
            if head.starts_with("GET /api/memory?") && head.contains("query=") {
                if let Mode::HoldFirstSearch(_) = &*guard {
                    if let Mode::HoldFirstSearch(release) = std::mem::replace(&mut *guard, Mode::Normal) { held = Some(release); }
                }
            }
        }
        let refuse = matches!(&*mode.lock().unwrap(), Mode::RefuseEdit);
        if let Some(release) = held { let _ = release.recv_timeout(Duration::from_secs(5)); }
        if head.starts_with("GET /api/memory/status") {
            respond(&mut socket, r#"{"enabled":true,"path":"/home/drishal/.pi/agent/book","chapters":2,"notes":3,"appendices":1}"#);
        } else if head.starts_with("GET /api/memory/project") {
            respond(&mut socket, r#"{"project":"github-com-drishal-awui"}"#);
        } else if head.starts_with("GET /api/memory?") && head.contains("query=") {
            respond(&mut socket, &serde_json::json!({"chapters": listing()["chapters"], "appendices": listing()["appendices"], "hits":[{"rel":"user/preferences.md","section":"Style","text":"- Be concise","score":4.0},{"rel":"user/preferences.md","section":"Environment","text":"- NixOS","score":2.0}]}).to_string());
        } else if head.starts_with("GET /api/memory?") || head.starts_with("GET /api/memory ") || head.starts_with("GET /api/memory HTTP") {
            respond(&mut socket, &listing().to_string());
        } else if head.starts_with("GET /api/memory/chapter") {
            respond(&mut socket, &chapter_text().to_string());
        } else if head.starts_with("GET /api/memory/changes") {
            let list = changes.lock().unwrap().clone();
            respond(&mut socket, &serde_json::json!({"changes": list}).to_string());
        } else if head.starts_with("POST /api/memory/notes") {
            let body: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
            let op = body["op"].as_str().unwrap_or_default();
            if refuse && op == "update" {
                respond(&mut socket, r#"{"ok":false,"rel":"user/preferences.md","note":"The note line is gone: the chapter changed under you."}"#);
            } else if op == "add" {
                let change = serde_json::json!({"id":"c3","at":1,"kind":"edit","rel":"user/notes.md","note":"Added: Fresh fact","undone":false});
                changes.lock().unwrap().insert(0, change.clone());
                respond(&mut socket, &serde_json::json!({"ok":true,"rel":"user/notes.md","note":"","changeId":"c3","undo":change}).to_string());
            } else {
                let note = if op == "delete" { "Deleted: No filler" } else { "Updated: Be concise" };
                let change = serde_json::json!({"id":"c2","at":1,"kind":"edit","rel":"user/preferences.md","note":note,"undone":false});
                changes.lock().unwrap().insert(0, change.clone());
                respond(&mut socket, &serde_json::json!({"ok":true,"rel":"user/preferences.md","note":"","changeId":"c2","undo":change}).to_string());
            }
        } else if head.contains("/undo") {
            let mut list = changes.lock().unwrap();
            for change in list.iter_mut() { if change["id"] == "c2" { change["undone"] = serde_json::json!(true); } }
            respond(&mut socket, r##"{"ok":true,"rel":"user/preferences.md","text":"# Preferences\n\n## Style\n- 2026-12-24 · Be concise\n- No filler\n","state":{"id":"c2","at":1,"kind":"edit","rel":"user/preferences.md","note":"Deleted: No filler","undone":true}}"##);
        } else if head.starts_with("PUT /api/settings") {
            respond(&mut socket, &body);
        } else if head.starts_with("GET /api/settings") {
            respond(&mut socket, &serde_json::to_string(&settings_ui::sample_draft().view().server).unwrap());
        } else {
            respond(&mut socket, r#"{"ok":true}"#);
        }
        });
    });
    (base, seen_rx)
}

fn drained(seen: &mpsc::Receiver<String>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(request) = seen.try_recv() { out.push(request); }
    out
}

fn memory_state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.settings_kicked = true;
    s.base = Some(base.to_string());
    s.session = Some(crate::session::Session::recorded(base, "memory-chat", serde_json::json!({
        "chatId":"memory-chat","harnessId":"fake","status":"idle","title":"Memory","items":[],"pending":[],"config":{},"capabilities":{},
        "workspace":{"id":"github-com-drishal-awui","path":"/workspace/awui","name":"awui"}
    })));
    s
}

fn runtime(s: State) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt
}

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    // The answers come from a real server on other threads, so a busy machine gets time, not a count of frames.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("state never settled ({what}): loading={} error={:?} in_flight={} selected={:?}", rt.state.memory.loading, rt.state.memory.error, rt.state.memory.in_flight, rt.state.memory.selected);
}

fn open_dialog(rt: &mut rune::Runtime<State>) {
    rt.update(|s, _| crate::memory_ui::open(s));
    settle(rt, "memory load", |s| s.memory.list.is_some() && !s.memory.loading && s.memory.project == "github-com-drishal-awui");
    rt.frame(0.0);
}

fn press(rt: &mut rune::Runtime<State>, key: &str) {
    let key = key.to_string();
    rt.update(|_s, tx| tx.scroll_into_view_in("memory-body", key.clone()));
    rt.frame(0.0);
    rt.click(&key);
    rt.frame(0.0);
}

fn key(k: Key) -> KeyEvent { KeyEvent { key: k, mods: Mods::default() } }

#[test]
fn open_lists_chapters_groups_and_opens_a_chapter() {
    let (base, _seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "Preferences"), "You chapter: {texts:?}");
    assert!(texts.iter().any(|t| t == "2 notes · How you work"), "chapter meta: {texts:?}");
    assert!(texts.iter().any(|t| t == "awui"), "project group uses the id's last part");
    press(&mut rt, "memory-chapter-user/preferences.md");
    settle(&mut rt, "chapter", |s| s.memory.document.is_some());
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "Style"), "section heading: {texts:?}");
    assert!(texts.iter().any(|t| t == "Environment"));
    assert!(texts.iter().any(|t| t.contains("Be concise")), "note row rendered");
}

#[test]
fn search_waits_220ms_groups_hits_and_opens_the_section() {
    let (base, seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    let _ = drained(&seen);
    rt.update(|s, _| { s.memory.query = rune::TextEdit::new(""); s.memory.query.focused = true; });
    rt.frame(0.0);
    rt.key(text("conc"));
    rt.frame(0.0);
    assert_eq!(rt.state.memory.query.text, "conc", "the field took the typed query");
    assert!(rt.state.memory.search_at > rt.state.now, "the search is paused 220 ms");
    let _ = drained(&seen);
    rt.update(|s, _| s.memory.search_at = 0.001);
    settle(&mut rt, "search hits", |s| s.memory.list.as_ref().and_then(|l| l.hits.as_ref()).is_some());
    let requests = drained(&seen);
    assert!(requests.iter().any(|r| r.starts_with("GET /api/memory?") && r.contains("query=conc")), "search went to the server: {requests:?}");
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "2 hits"), "hit count: {texts:?}");
    press(&mut rt, "memory-hit-user/preferences.md-1");
    settle(&mut rt, "hit opens its chapter", |s| s.memory.document.is_some());
    assert!(rt.state.memory.open_sections.contains("Environment"), "the hit's own section opened: {:?}", rt.state.memory.open_sections);
    assert!(!rt.state.memory.open_sections.contains("Style"));
}

#[test]
fn edit_with_enter_sends_the_exact_body_and_a_refusal_keeps_the_sentence() {
    let (base, seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    press(&mut rt, "memory-chapter-user/preferences.md");
    settle(&mut rt, "chapter", |s| s.memory.document.is_some());
    rt.frame(0.0);
    press(&mut rt, "memory-edit-button-0-1");
    assert!(rt.state.memory.editing.is_some(), "the note row turned into a field");
    rt.update(|s, _| { if let Some(edit) = &mut s.memory.editing { edit.text = rune::TextEdit::new(""); edit.text.focused = true; } });
    rt.frame(0.0);
    rt.key(text("No filler at all"));
    rt.frame(0.0);
    rt.frame(0.0);
    let _ = drained(&seen);
    // Enter in the focused field saves.
    rt.key(key(Key::Enter));
    settle(&mut rt, "edit saved", |s| !s.memory.busy && s.memory.editing.is_none() && !s.memory.in_flight_changes());
    let requests = drained(&seen);
    let post = requests.iter().find(|r| r.starts_with("POST /api/memory/notes")).expect("note POST");
    let body: serde_json::Value = serde_json::from_str(post.split('\n').nth(1).unwrap_or_default()).unwrap();
    assert_eq!(body, serde_json::json!({"op":"update","rel":"user/preferences.md","old":"No filler","text":"No filler at all"}), "edit body: {post}");

    // A refused edit keeps the field and shows the server's sentence.
    let (base, _seen) = spawn_fake(Mode::RefuseEdit);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    press(&mut rt, "memory-chapter-user/preferences.md");
    settle(&mut rt, "chapter", |s| s.memory.document.is_some());
    rt.frame(0.0);
    press(&mut rt, "memory-edit-button-0-1");
    rt.update(|s, _| crate::memory_ui::save_edit(s));
    settle(&mut rt, "refusal", |s| s.memory.editing.as_ref().is_some_and(|e| e.error.is_some()));
    rt.frame(0.0);
    let error = rt.state.memory.editing.as_ref().unwrap().error.clone().unwrap_or_default();
    assert!(error.contains("chapter changed under you"), "refusal sentence: {error}");
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t.contains("chapter changed under you")), "the sentence is drawn under the field: {texts:?}");
}

#[test]
fn delete_pushes_an_undo_toast_that_restores_the_chapter() {
    let (base, seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    press(&mut rt, "memory-chapter-user/preferences.md");
    settle(&mut rt, "chapter", |s| s.memory.document.is_some());
    rt.frame(0.0);
    let _ = drained(&seen);
    press(&mut rt, "memory-delete-0-1");
    settle(&mut rt, "delete saved", |s| s.toasts.toasts.iter().any(|t| t.action.is_some()));
    let requests = drained(&seen);
    let post = requests.iter().find(|r| r.starts_with("POST /api/memory/notes")).expect("delete POST");
    let body: serde_json::Value = serde_json::from_str(post.split('\n').nth(1).unwrap_or_default()).unwrap();
    assert_eq!(body, serde_json::json!({"op":"delete","rel":"user/preferences.md","old":"No filler"}));
    rt.frame(0.0);
    let undo_id = rt.state.toasts.undo_front_id().expect("an Undo toast stands");
    rt.update(|s, _| { if let Some(run) = s.toasts.take_action(&undo_id) { run(s); } s.toasts.dismiss(&undo_id, s.now); });
    settle(&mut rt, "undo", |s| !s.memory.busy && s.memory.in_flight_changes() == false);
    let requests = drained(&seen);
    assert!(requests.iter().any(|r| r.starts_with("POST /api/memory/changes/c2/undo")), "undo route: {requests:?}");
    assert!(rt.state.memory.changes.get("c2").is_some_and(|c| c.undone), "the change row reads undone");
}

#[test]
fn escape_in_an_edit_cancels_the_edit_and_keeps_the_dialog_open() {
    let (base, _seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    press(&mut rt, "memory-chapter-user/preferences.md");
    settle(&mut rt, "chapter", |s| s.memory.document.is_some());
    rt.frame(0.0);
    press(&mut rt, "memory-edit-button-0-1");
    rt.update(|s, _| { s.memory.editing.as_mut().unwrap().text.focused = true; });
    rt.frame(0.0);
    rt.key(key(Key::Escape));
    rt.frame(0.0);
    assert!(rt.state.memory.editing.is_none(), "Escape cancels the edit");
    assert!(rt.state.memory.open, "and not the dialog");
}

#[test]
fn a_late_search_answer_never_replaces_a_newer_one() {
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (base, _seen) = spawn_fake(Mode::HoldFirstSearch(release_rx));
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    // First search: held by the fixture.
    rt.update(|s, _| { s.memory.query = rune::TextEdit::new("co"); crate::memory_ui::refresh(s); });
    settle(&mut rt, "first search in flight", |s| s.memory.in_flight > 0);
    // Second search answers first with a narrower set.
    rt.update(|s, _| { s.memory.query = rune::TextEdit::new("concise"); crate::memory_ui::refresh(s); });
    settle(&mut rt, "second search answered", |s| s.memory.answered_read == s.memory.read_serial && s.memory.list.as_ref().and_then(|l| l.hits.as_ref()).is_some());
    let newer = rt.state.memory.read_serial;
    let _ = release_tx.send(());
    // Drain the late answer, which carries an older serial.
    settle(&mut rt, "the late answer", |s| s.memory.in_flight == 0);
    assert_eq!(rt.state.memory.answered_read, newer, "the older serial was dropped");
    assert!(rt.state.memory.list.as_ref().and_then(|l| l.hits.as_ref()).is_some_and(|hits| hits.len() == 2));
}

#[test]
fn add_form_saves_and_opens_the_new_chapter() {
    let (base, seen) = spawn_fake(Mode::Normal);
    let mut rt = runtime(memory_state(&base));
    open_dialog(&mut rt);
    press(&mut rt, "memory-add");
    rt.frame(0.0);
    // Save is disabled until chapter and text are filled; the scope defaults to the project.
    rt.update(|s, _| { let adding = s.memory.adding.as_mut().expect("form"); adding.chapter = rune::TextEdit::new("notes"); adding.section = rune::TextEdit::new("Facts"); adding.text = rune::TextEdit::new("Fresh fact"); });
    rt.frame(0.0);
    let _ = drained(&seen);
    press(&mut rt, "memory-note-save");
    settle(&mut rt, "note added", |s| s.memory.adding.is_none() && !s.memory.busy && s.memory.selected.as_deref() == Some("user/notes.md"));
    let requests = drained(&seen);
    let post = requests.iter().find(|r| r.starts_with("POST /api/memory/notes")).expect("add POST");
    let body: serde_json::Value = serde_json::from_str(post.split('\n').nth(1).unwrap_or_default()).unwrap();
    assert_eq!(body["op"], "add");
    assert_eq!(body["scope"], "project");
    assert_eq!(body["project"], "github-com-drishal-awui");
    assert_eq!(body["chapter"], "notes");
    assert_eq!(body["section"], "Facts");
    assert_eq!(body["text"], "Fresh fact");
}

#[test]
fn settings_draft_sends_only_what_changed() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.settings_kicked = true;
    s.settings.open = true;
    s.settings.section = settings_ui::section_at("memory");
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    assert!(s.settings.draft.as_ref().unwrap().patch().as_object().is_some_and(|patch| patch.is_empty()), "unchanged draft sends nothing");
    let mut rt = runtime(s);
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t.contains("Turning it on enables keyword recall and the Memory screen.")), "the section note: {texts:?}");
    rt.click("switch-Use shared memory");
    rt.frame(0.0);
    rt.update(|s, _| { s.settings.fields.memory_dir = rune::TextEdit::new("/moved"); crate::settings_ui::sync(s); });
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().patch(), serde_json::json!({"memoryEnabled": true, "memoryDir": "/moved"}));
}

#[test]
fn a_saved_setting_reads_the_book_again() {
    let (base, seen) = spawn_fake(Mode::Normal);
    let mut s = memory_state(&base);
    s.settings.open = true;
    let draft = settings_ui::sample_draft();
    let accepted = draft.view().server.clone();
    s.settings.draft = Some(draft);
    let (tx, rx) = mpsc::channel();
    s.settings_rx = Some(rx);
    tx.send(settings_ui::SettingsMsg::Saved(Ok(accepted))).unwrap();
    let mut rt = runtime(s);
    settle(&mut rt, "status after the save", |s| s.memory.status.is_some());
    assert!(rt.state.memory_enabled, "Open memory and the palette follow the save");
    assert!(drained(&seen).iter().any(|head| head.contains("/api/memory/status")));
}

#[test]
fn a_phone_wide_screen_lights_only_the_chosen_scope() {
    let mut s = State::new();
    memory_ui::scene(&mut s, false, "memory-narrow");
    let mut rt = rune::Runtime::new(s, crate::view, (400.0, 760.0), rune::Env::new(true, 1.0));
    for _ in 0..60 { rt.frame(0.016); }
    let rect = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn")).rect;
    let (pill, group, search, add, room) = (rect("memory-scope-pill"), rect("memory-scope"), rect("memory-search-row"), rect("memory-add"), rect("memory-room"));
    assert!(pill[2] < group[2] / 3.0, "one tab wide: {pill:?} in {group:?}");
    assert_eq!(group[0], search[0], "the tabs and the search share a left edge");
    assert!((group[0] + group[2] - add[0] - add[2]).abs() < 1.0, "the tabs and Add note share a right edge: {group:?} {add:?}");
    assert!(add[0] + add[2] <= room[0] + room[2] - 12.0, "Add note keeps the card's inset");
}

trait InFlight { fn in_flight_changes(&self) -> bool; }
impl InFlight for memory_ui::MemoryState {
    fn in_flight_changes(&self) -> bool { self.in_flight > 0 }
}
