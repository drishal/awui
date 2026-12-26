//! Real-key proof for the composer's saved prompts: typing `#`, picking one, filling its
//! `{{blanks}}` with Tab between them, and sending the exact text; and the manager dialog
//! saving and deleting through the server's real `/api/prompts` routes on loopback.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use crate::*;
use awui_view::prompt_blanks;

fn read_request(socket: &mut std::net::TcpStream) -> String {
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

const BOOTSTRAP: &str = r#"{"version":"0","build":"test","auth":{"mode":"local","username":null,"remoteEnabled":false},"harnesses":[],"roots":[],"home":"/tmp"}"#;

fn respond(socket: &mut std::net::TcpStream, body: &str) {
    socket
        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
        .unwrap();
}

fn settle(rt: &mut rune::Runtime<State>, what: &str, mut done: impl FnMut(&State) -> bool) {
    for _ in 0..300 {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(0.016);
        if done(&rt.state) { return; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let p = &rt.state.prompts;
    panic!("state never settled ({what}): list={:?} busy={:?} selected={:?} error={:?} name={:?} editor={:?} confirm={}", p.list.as_ref().map(Vec::len), p.busy, p.selected, p.error, p.name.text, p.editor.text, p.confirm_delete);
}

fn recorded_session(chat: &str, native: &str) -> session::Session {
    session::Session::recorded("http://127.0.0.1:1", chat, serde_json::json!({
        "chatId": chat, "sessionId": native, "harnessId": "fake", "status": "idle", "title": "live",
        "items": [], "pending": [], "capabilities": {}, "config": {},
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    }))
}

fn demo_image(id: f64) -> awui_view::images::PendingImage {
    awui_view::images::PendingImage { id, mime_type: awui_view::images::ImageMimeType::Png, data: "AAAA".into(), width: None, height: None }
}

fn parked(id: &str) -> crate::composer_send::ParkedPaste {
    crate::composer_send::ParkedPaste { id: id.into(), path: format!("/tmp/{id}"), bytes: 1024, lines: 12 }
}

fn key(rt: &mut rune::Runtime<State>, key: rune::Key) {
    rt.key(rune::KeyEvent { key, mods: rune::Mods::default() });
}

#[test]
fn at_mentions_complete_at_the_caret_query_the_server_and_ignore_old_answers() {
    let (tx,rx) = mpsc::channel();
    // An answer from another workspace cannot occupy the selection state.
    let _ = tx.send(mention_ui::Loaded::Files { workspace:"other".into(),query:String::new(),files:vec!["not-your-file".into()] });
    fn ensure_discarded(s:&mut State,rx:mpsc::Receiver<mention_ui::Loaded>) {
        s.mention.loading=Some(rx);
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}",listener.local_addr().unwrap());
    let (reads_tx,reads_rx) = mpsc::channel::<String>();
    let mut read_queries: Vec<String> = Vec::new();
    let worker = std::thread::spawn(move || {
        let mut answered=0;
        loop {
            let (mut socket,_) = listener.accept().unwrap();
            let req=read_request(&mut socket);
            if req.starts_with("GET /api/workspaces/ws/files") {
                answered += 1;
                let q=req.split_once("q=").map(|(_,q)|q.split(' ').next().unwrap_or_default()).unwrap_or_default();
                reads_tx.send(q.to_string()).unwrap();
                respond(&mut socket,&format!(r#"{{"files":["{q}.rs","src/emoji😀.rs"]}}"#));
            } else {
                respond(&mut socket,BOOTSTRAP);
            }
            if answered >= 1 { break; }
        }
    });
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream=true;
    s.session=Some(session::Session::recorded(&base,"mention",serde_json::json!({
        "chatId":"mention","sessionId":"fake:mention","harnessId":"fake","status":"idle","items":[],"pending":[],"capabilities":{},"workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();
    s.capture_tab_session();
    s.session=s.tab_lifecycle.take_current();
    s.memento_session = None;
    s.draft.text="Fix 😀 then @mai, keep [Image #1] here".into();
    s.draft.focused = true;
    s.composer.images.push(demo_image(1.0));
    let marker_utf16 = awui_view::strings::utf16_len(&s.draft.text[..s.draft.text.find("[Image #1]").unwrap_or(0)]);
    s.composer.refs=vec![awui_view::draft_chips::ImageRefRange { id:1,start:marker_utf16 as i64,length:10 }];
    s.draft.set_caret(awui_view::strings::utf16_to_byte(&s.draft.text,16));
    s.draft.focused=true;
    ensure_discarded(&mut s,rx);
    let mut rt=rune::Runtime::new(s,crate::view,(1280.0,800.0),rune::Env::new(true,1.0));
    assert_eq!(rt.state.mention.files_for.as_deref(),None,"the test has no previous unrelated listing");
    rt.frame(0.0);
    for _ in 0..500 {
        rt.update(|s,tx| { crate::poll(s,0.016,tx); });
        rt.frame(0.016);
        read_queries.extend(reads_rx.try_iter());
        if read_queries.iter().any(|query|query=="mai") && rt.elements().iter().any(|element|element.role=="option") { break; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    read_queries.extend(reads_rx.try_iter());
    rt.click_by_role("option", "@src/emoji😀.rs src/emoji😀.rs");
    assert!(rt.state.draft.text.starts_with("Fix 😀 then @"),"the prefix is never replaced");
    assert!(rt.state.draft.text.contains(", keep [Image #1] here"),"the later prose and image tag stay: {}",rt.state.draft.text);
    if rt.state.composer.refs.is_empty() {
        panic!("image marker must survive as an attachment: {}",rt.state.draft.text);
    }
    assert_eq!(rt.state.composer.refs.len(),1,"the reference chip is preserved");
    assert!(read_queries.iter().any(|q|q=="mai"),"the typed UTF16 query, not the initial whole draft, reaches the server: {read_queries:?}");
    worker.join().unwrap();
    read_queries.extend(reads_rx.try_iter());
    let (sent,old) = mpsc::channel();
    rt.update(|s,_| {
        s.mention.files_for=Some("ws".into()); s.mention.files_query=Some("main".into());
        s.mention.loading=Some(old); s.mention.files=None;
    });
    sent.send(mention_ui::Loaded::Files { workspace:"ws".into(),query:"old".into(),files:vec!["stale.rs".into()] }).unwrap();
    rt.update(|s,tx| { crate::poll(s,0.016,tx); });
    assert_eq!(rt.state.mention.files,None,"the outdated response cannot overwrite the current query");
}

#[test]
fn hash_menu_pick_fills_blanks_by_tab_and_sends_the_exact_text() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut s = State::new();
    s.session = Some(session::Session::recorded(&base, "chat-1", serde_json::json!({
        "chatId":"chat-1", "harnessId":"fake", "status":"idle", "title":"live",
        "items": [], "pending": [], "capabilities": {},
        "config": {}, "workspace": {"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();
    s.mention.prompts = Some(vec![
        prompt_blanks::SavedPrompt { id: "review".into(), name: "review".into(), text: "Review {{file}} and list its risks for {{what}}".into(), updated_at: 0.0 },
        prompt_blanks::SavedPrompt { id: "tidy".into(), name: "tidy".into(), text: "Tidy the imports".into(), updated_at: 0.0 },
    ]);
    s.draft = rune::TextEdit::new("#re");
    s.draft.focused = true;
    s.draft.set_caret(s.draft.text.len());

    let (sent_tx, sent_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let body = read_request(&mut socket);
            if body.starts_with("POST /api/chats/chat-1/messages ") {
                sent_tx.send(body).unwrap();
                respond(&mut socket, r#"{"accepted":true}"#);
                return;
            }
            respond(&mut socket, BOOTSTRAP);
        }
    });

    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.elements().iter().any(|e| e.key.as_deref() == Some("mention-0") && e.label.as_deref() == Some("#review Review ‹file› and list its risks for ‹what›")),
        "the # menu lists the matching prompt by name and gist: {:?}",
        rt.elements().iter().filter_map(|e| e.label.clone()).collect::<Vec<_>>()
    );
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("manage-saved-prompts")), "the menu offers Manage saved prompts…");

    // Pick it: the draft is replaced and the first blank is selected to type over.
    rt.click("mention-0");
    rt.frame(0.0);
    let text = "Review {{file}} and list its risks for {{what}}";
    assert_eq!(rt.state.draft.text, text);
    let first = prompt_blanks::blanks(text)[0].clone();
    assert_eq!(
        rt.state.draft.range(),
        (awui_view::strings::utf16_to_byte(text, first.start), awui_view::strings::utf16_to_byte(text, first.end)),
        "the first blank is selected"
    );

    // Fill both blanks, Tab moving between them, then send the exact text. The pick already
    // proved its selection above; clicking back into the field is the kit's pointer focus, so
    // the blank is reselected before typing over it.
    rt.click("composer-input");
    rt.frame(0.0);
    rt.update(|s, _| {
        let t = s.draft.text.clone();
        let b = prompt_blanks::blanks(&t)[0].clone();
        s.draft.set_selection(awui_view::strings::utf16_to_byte(&t, b.start), awui_view::strings::utf16_to_byte(&t, b.end));
    });
    key(&mut rt, rune::Key::Text("src/main.rs".into()));
    rt.frame(0.0);
    key(&mut rt, rune::Key::Tab);
    rt.frame(0.0);
    let filled = "Review src/main.rs and list its risks for {{what}}";
    assert_eq!(rt.state.draft.text, filled);
    let remaining = prompt_blanks::blanks(filled)[0].clone();
    assert_eq!(
        rt.state.draft.range(),
        (awui_view::strings::utf16_to_byte(filled, remaining.start), awui_view::strings::utf16_to_byte(filled, remaining.end)),
        "Tab selected the second blank"
    );
    key(&mut rt, rune::Key::Text("the auth code".into()));
    rt.frame(0.0);
    let expected = "Review src/main.rs and list its risks for the auth code";
    assert_eq!(rt.state.draft.text, expected);

    key(&mut rt, rune::Key::Enter);
    rt.frame(0.0);
    let body = sent_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the send reached the server");
    server.join().unwrap();
    assert!(body.starts_with("POST /api/chats/chat-1/messages "), "{body}");
    let sent: serde_json::Value = serde_json::from_str(body.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
    assert_eq!(sent["text"], expected, "the server received the filled prompt exactly: {body}");
    assert!(rt.state.draft.text.is_empty(), "a sent draft clears");
}

#[test]
fn manager_saves_and_deletes_through_the_real_prompt_routes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut s = State::new();
    s.session = Some(session::Session::recorded(&base, "chat-1", serde_json::json!({
        "chatId":"chat-1", "harnessId":"fake", "status":"idle", "title":"live",
        "items": [], "pending": [], "capabilities": {},
        "config": {}, "workspace": {"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();

    let seed = r#"{"id":"seed-1","name":"tidy","text":"Tidy {{area}}","updatedAt":1}"#;
    let saved = r#"{"id":"srv-1","name":"review","text":"Review {{file}}","updatedAt":2}"#;
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let seed = seed.to_string();
        let saved = saved.to_string();
        let mut prompt_reads = 0;
        let mut prompt_routes = 0;
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            let got = read_request(&mut socket);
            let head = got.lines().next().unwrap_or_default().to_string();
            if head.starts_with("GET /api/prompts") {
                prompt_reads += 1;
                prompt_routes += 1;
                seen_tx.send(got).unwrap();
                let body = if prompt_reads == 2 { format!(r#"{{"prompts":[{seed},{saved}]}}"#) } else { format!(r#"{{"prompts":[{seed}]}}"#) };
                respond(&mut socket, &body);
            } else if head.starts_with("POST /api/prompts") {
                prompt_routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, &saved);
            } else if head.starts_with("DELETE /api/prompts/srv-1") {
                prompt_routes += 1;
                seen_tx.send(got).unwrap();
                respond(&mut socket, r#"{"ok":true}"#);
            } else {
                respond(&mut socket, BOOTSTRAP);
                continue;
            }
            if prompt_routes >= 5 { return; }
        }
    });

    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.update(|s, _| prompt_ui::open(s, Some("Review {{file}}".into())));
    settle(&mut rt, "initial list", |s| s.prompts.list.is_some());
    assert_eq!(rt.state.prompts.editor.text, "Review {{file}}", "the draft seeds the new prompt");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("saved-prompts-room")), "the manager dialog is drawn");

    // Name the seeded draft and save it; the server's answer becomes the selection.
    rt.click("prompt-name");
    rt.frame(0.0);
    key(&mut rt, rune::Key::Text("review".into()));
    rt.frame(0.0);
    assert_eq!(rt.state.prompts.name.text, "review");
    rt.click("prompt-save");
    settle(&mut rt, "save", |s| s.prompts.busy.is_none() && s.prompts.selected.as_deref() == Some("srv-1"));
    assert_eq!(rt.state.prompts.list.as_ref().map(Vec::len), Some(2), "the canonical list came back");
    assert_eq!(rt.state.mention.prompts.as_ref().map(Vec::len), Some(2), "the # menu cache kept step");

    // Delete asks once in place, then deletes by the server id.
    rt.click("prompt-delete");
    assert!(rt.state.prompts.confirm_delete, "the first Delete asks to confirm");
    rt.click("prompt-delete");
    settle(&mut rt, "delete", |s| s.prompts.busy.is_none() && s.prompts.list.as_ref().is_some_and(|list| list.len() == 1));
    assert_eq!(rt.state.prompts.selected.as_deref(), Some("seed-1"), "with the deleted prompt gone the first remaining one is picked, as the web picks it");
    server.join().unwrap();

    let seen: Vec<String> = seen_rx.try_iter().collect();
    assert_eq!(seen.len(), 5, "list, save, list, delete, list: {seen:?}");
    let posted: serde_json::Value = serde_json::from_str(seen[1].split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
    assert_eq!(posted, serde_json::json!({"name":"review","text":"Review {{file}}"}), "the save body is exactly name and text");
    assert!(seen[3].starts_with("DELETE /api/prompts/srv-1 "), "delete used the server id: {}", seen[3].lines().next().unwrap_or_default());
}

#[test]
fn drafts_and_attachments_survive_tab_switch_and_text_survives_a_rebuilt_state() {
    // Tab switch: each chat's own text, images, refs and parked pastes come back with it.
    let dir = std::env::temp_dir().join(format!("awui-rune-composer-drafts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prefs_path = dir.join("prefs.json");
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::at(prefs_path.clone());
    s.session = Some(recorded_session("chat-a", "fake:a"));
    s.apply_session();
    s.draft = rune::TextEdit::new("draft A \u{1f600}");
    s.composer.images = vec![demo_image(1.0)];
    s.composer.refs = vec![awui_view::draft_chips::ImageRefRange { id: 1, start: 7, length: 10 }];
    s.composer.pastes = vec![parked("paste-a")];
    s.capture_tab_session();

    s.session = Some(recorded_session("chat-b", "fake:b"));
    s.apply_session();
    s.restore_tab_mementos("fake:b");
    assert_eq!(s.draft.text, "", "B starts empty");
    assert!(s.composer.images.is_empty() && s.composer.pastes.is_empty(), "B inherits none of A's attachments");
    s.draft = rune::TextEdit::new("draft B");
    s.composer.pastes = vec![parked("paste-b")];
    s.capture_tab_session();

    s.session = Some(recorded_session("chat-a2", "fake:a"));
    s.apply_session();
    s.restore_tab_mementos("fake:a");
    assert_eq!(s.draft.text, "draft A \u{1f600}");
    assert_eq!(s.composer.images.iter().map(|image| image.id).collect::<Vec<_>>(), vec![1.0], "A's image came back");
    assert_eq!(s.composer.refs.len(), 1);
    assert_eq!(s.composer.pastes.iter().map(|paste| paste.id.as_str()).collect::<Vec<_>>(), vec!["paste-a"], "A's parked paste came back, undeleted");

    // Restart: a rebuilt State over the same prefs file brings the text draft back by session
    // id. Images and pastes do not survive a reload, on the web either (draft-images.ts).
    s.prefs.flush();
    drop(s);
    let mut rebuilt = State::new();
    rebuilt.prefs = crate::prefs::Prefs::at(prefs_path.clone());
    let saved = awui_view::tabs::load_tabs(rebuilt.prefs.value("tabs"));
    assert!(saved.tabs.iter().any(|tab| tab.session_id.as_deref() == Some("fake:a")), "the saved tabs kept A's native identity");
    rebuilt.tab_lifecycle.restore(saved, &[], "http://127.0.0.1:1", &rebuilt.prefs);
    rebuilt.session = Some(recorded_session("chat-a3", "fake:a"));
    rebuilt.restore_tab_mementos("fake:a");
    assert_eq!(rebuilt.draft.text, "draft A \u{1f600}", "the text draft survives the rebuild");
    assert!(rebuilt.composer.images.is_empty() && rebuilt.composer.pastes.is_empty(), "attachments are in-memory only, as on the web");
    let _ = std::fs::remove_dir_all(&dir);
}
