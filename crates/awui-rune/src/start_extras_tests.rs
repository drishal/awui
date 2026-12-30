//! Runtime and loopback proof for the start screen's leftovers (start_extras_ui.rs): the harness
//! mark's web fallback glyph and base-harness resolution, the attach button's disabled/phone
//! faces, image paste/drop onto the start composer, and favourite-model drag-to-reorder
//! persisted through the real `PUT /api/settings` modelPrefs route on a loopback fixture.
use std::io::{Read, Write};
use base64::Engine as _;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use rune::{ClipboardContent, ClipboardImage, Key, KeyEvent, Mods, Runtime};

use crate::State;
use awui_view::model_prefs::ModelPrefs;

fn runtime(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

fn centre(r: [f32; 4]) -> (f32, f32) { (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0) }

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames { rt.frame(1.0 / 60.0); }
}

fn start_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::start_ui::scene(&mut s);
    s
}

/// A harness with no built-in mark and no base harness (`HarnessMark`'s fallback case).
fn custom_harness(id: &str, name: &str) -> awui_client::HarnessStatus {
    let mut h = crate::start_ui::fixture_harness();
    h.id = id.into();
    h.display_name = name.into();
    h
}

#[test]
fn a_harness_without_a_mark_wears_the_webs_fallback_glyph_not_an_initial() {
    let mut s = start_state();
    s.start.harnesses = vec![custom_harness("acp-thing", "Thing")];
    s.start.harness = "acp-thing".into();
    let mut rt = runtime(s, 1200.0, 900.0);
    settle(&mut rt, 4);
    let fallback = rect(&rt, "start-agent-mark-fallback");
    assert_eq!((fallback[2], fallback[3]), (16.0, 16.0), "the glyph fills the chip's 16px mark tile");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("start-agent-mark-glyph")), "the fallback glyph is drawn");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("start-agent-mark")), "no built-in mark is claimed for a custom harness");

    // The menu row wears the same glyph at 17px (the web's harness-option dot).
    rt.click("start-agent");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("mark-fallback")), "the menu row wears the fallback glyph too");
}

#[test]
fn an_instance_wears_its_base_harnesses_mark_on_the_start_chip() {
    let mut s = start_state();
    let mut instance = custom_harness("my-instance", "My Pi");
    instance.base_id = Some("pi".into());
    s.start.harnesses = vec![instance];
    s.start.harness = "my-instance".into();
    let mut rt = runtime(s, 1200.0, 900.0);
    settle(&mut rt, 4);
    let mark = rect(&rt, "start-agent-mark");
    assert_eq!((mark[2], mark[3]), (16.0, 16.0));
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("start-agent-mark-fallback")), "a base_id resolves the built-in mark, no fallback");
}

#[test]
fn the_start_attach_button_disables_at_the_cap_and_while_starting_and_grows_on_a_phone() {
    let mut rt = runtime(start_state(), 1200.0, 900.0);
    settle(&mut rt, 3);
    let attach = |rt: &Runtime<State>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("start-attach")).expect("start attach");
    let first = attach(&rt);
    assert_eq!(first.label.as_deref(), Some("Attach images"));
    assert!(!first.disabled, "below the cap the button is live");
    assert_eq!((first.rect[2], first.rect[3]), (32.0, 32.0), "the composer's icon-button face on desktop");

    rt.update(|s, _| {
        for _ in 0..crate::composer_send::MAX_IMAGES {
            crate::composer_images::add_image_from_bytes(s, "image/png", b"png-bytes", Some(4.0), Some(2.0));
        }
    });
    rt.frame(0.0);
    assert_eq!(rt.state.composer.images.len(), crate::composer_send::MAX_IMAGES);
    assert!(attach(&rt).disabled, "at the per-message cap the web disables Attach images");

    let mut busy = runtime(start_state(), 1200.0, 900.0);
    busy.update(|s, _| s.start.busy = true);
    busy.frame(0.0);
    assert!(attach(&busy).disabled, "while the first send is in flight the button is disabled");

    let mut phone = runtime(start_state(), 390.0, 800.0);
    settle(&mut phone, 3);
    let small = attach(&phone);
    assert_eq!((small.rect[2], small.rect[3]), (44.0, 44.0), "the web's 44px phone touch target");
}

fn png_clipboard() -> ClipboardContent {
    // A 4x2 straight-alpha image, encoded to PNG the way a screenshot paste arrives.
    let rgba: Vec<u8> = (0..4 * 2 * 4).map(|i| (i % 251) as u8).collect();
    let image = ClipboardImage::from_rgba(4, 2, &rgba).expect("a small RGBA image encodes");
    ClipboardContent::new("").with_image(image)
}

#[test]
fn an_image_pasted_or_dropped_on_the_start_composer_attaches_with_the_chats_thumbnails() {
    let mut rt = runtime(start_state(), 1200.0, 900.0);
    settle(&mut rt, 3);
    rt.click("composer-input");
    rt.frame(0.0);
    rt.paste_content(png_clipboard());
    rt.frame(0.0);
    assert_eq!(rt.state.composer.images.len(), 1, "the pasted image attaches on the start screen");
    assert!(rt.state.draft.text.contains("[Image #1]"), "the draft names the attachment: {:?}", rt.state.draft.text);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("image-chip-1")), "the same 112px thumbnail tile as the chat composer");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("image-chip-1-face")), "the thumbnail carries its picture");

    // An OS drop of an image file onto the card attaches the same way; a text file does not.
    let dir = std::env::temp_dir().join(format!("awui-start-extras-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let image = dir.join("shot.png");
    std::fs::write(&image, base64::Engine::decode(&base64::engine::general_purpose::STANDARD, "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAFElEQVR4nGP8z8DwnwEKmBgYGJ4BACTUA/9rVnpxAAAAAElFTkSuQmCC").unwrap()).unwrap();
    let note = dir.join("notes.txt");
    std::fs::write(&note, b"hi").unwrap();
    let card = rect(&rt, "composer-card");
    let (cx, cy) = centre(card);
    rt.drop_files(vec![note, image], Some((cx, cy)));
    rt.frame(0.0);
    settle(&mut rt, 3);
    assert_eq!(rt.state.composer.images.len(), 2, "the dropped image attaches, the text file does not");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("image-chip-2")), "the dropped image gets the same thumbnail");
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------ favourite drag

const FAV_A: &str = "pi/deepseek-v4.1-flash";
const FAV_B: &str = "anthropic/claude-opus-4.6";
const FAV_C: &str = "opencode-go/gpt-5.5";

fn picker_state(reduced: bool) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::picker_ui::scene_model_picker(&mut s);
    s.reduced = reduced;
    s.start.model_prefs.insert("pi".into(), ModelPrefs { favorites: vec![FAV_A.into(), FAV_B.into(), FAV_C.into()], hidden: vec![], custom: vec![] });
    crate::picker_ui::close(&mut s);
    s.start.model = Some(FAV_A.into());
    s.open_model_picker("");
    s
}

fn favorites(s: &State) -> Vec<String> {
    s.start.model_prefs.get("pi").map(|p| p.favorites.clone()).unwrap_or_default()
}

fn picker_runtime(s: State, reduced: bool) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    if reduced { rt.set_system_reduced_motion(true); }
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    rt
}

/// Drag the first favourite row down past the third; returns the release point (where the
/// pointer was moved to, as a real hand releases there).
fn drag_first_favourite_to_third(rt: &mut Runtime<State>) -> (f32, f32) {
    let first = rect(rt, "model-opt-0");
    let third = rect(rt, "model-opt-2");
    let (x, y) = centre(first);
    let dy = centre(third).1 - y + 18.0;
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + dy);
    rt.frame(1.0 / 60.0);
    (x, y + dy)
}

#[test]
fn dragging_a_favourite_row_reorders_the_saved_order_and_the_release_chooses_nothing() {
    let mut rt = picker_runtime(picker_state(false), false);
    assert_eq!(favorites(&rt.state), vec![FAV_A, FAV_B, FAV_C]);
    let first = rect(&rt, "model-opt-0");
    let drop = drag_first_favourite_to_third(&mut rt);
    let drag = rt.state.picker.as_ref().and_then(|p| p.fav_drag.clone()).expect("the drag lifts");
    assert!(drag.active && drag.from == 0 && drag.to == 2, "the first favourite is over the third slot: {drag:?}");
    settle(&mut rt, 24);
    let pose = rt.presented_pose("model-opt-0").expect("lifted pose");
    assert!(pose.scale() > 1.01, "the lifted row scales up ({})", pose.scale());
    assert!(!pose.shadows().is_empty(), "the lifted row carries the float shadow");
    let _ = first;
    rt.pointer_up(drop.0, drop.1);
    settle(&mut rt, 6);
    assert!(rt.state.picker.as_ref().is_some_and(|p| p.fav_drag.is_none()), "the drop ends the drag");
    assert_eq!(favorites(&rt.state), vec![FAV_B, FAV_C, FAV_A], "the drop saves the new favourites order");
    assert!(rt.state.picker.is_some(), "the release is not a click: the picker stays open");
    assert_eq!(rt.state.start.model.as_deref(), Some(FAV_A), "the release does not choose the dragged model");
    // The rows now draw in the saved order.
    let labels: Vec<Option<String>> = rt.elements().iter().filter(|e| e.role == "option").filter_map(|e| e.label.clone().map(Some)).take(3).collect();
    let names: Vec<String> = rt.elements().iter().filter(|e| e.role == "option").filter_map(|e| e.label.clone()).collect();
    let _ = labels;
    assert!(names.len() >= 3 && names[0].contains("Claude Opus") && names[2].contains("DeepSeek"), "the menu redraws in the new order: {names:?}");
}

#[test]
fn a_short_press_on_a_favourite_row_still_chooses_it() {
    let mut rt = picker_runtime(picker_state(false), false);
    let (x, y) = centre(rect(&rt, "model-opt-0"));
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + 2.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y + 2.0);
    settle(&mut rt, 4);
    assert!(rt.state.picker.is_none(), "a short press chooses and closes, as before");
    assert_eq!(rt.state.start.model.as_deref(), Some(FAV_A));
    assert_eq!(favorites(&rt.state), vec![FAV_A, FAV_B, FAV_C], "a click reorders nothing");
}

#[test]
fn reduced_motion_lands_the_favourite_drag_at_once() {
    let mut rt = picker_runtime(picker_state(true), true);
    let second = rect(&rt, "model-opt-1");
    let first_top = rect(&rt, "model-opt-0")[1];
    let drop = drag_first_favourite_to_third(&mut rt);
    let stepped = rt.presented("model-opt-1").map(|(r, _)| r).expect("presented");
    assert!((stepped[1] - (second[1] - rect(&rt, "model-opt-0")[3])).abs() < 1.0, "reduced motion steps aside at once: {stepped:?} vs {second:?}");
    rt.pointer_up(drop.0, drop.1);
    // One frame starts the drop; reduced motion completes it within the next beats, where the
    // spring would still be travelling (its curve runs 0.38s).
    for _ in 0..3 { rt.frame(1.0 / 60.0); }
    assert_eq!(favorites(&rt.state), vec![FAV_B, FAV_C, FAV_A], "the drop still lands");
    // Row keys follow flat position: after the drop model-opt-0 draws B again at the first slot.
    // It stepped up to {first_top - 34} during the drag; reduced motion has it home within
    // these beats, where the spring would still be travelling.
    let landed = rt.presented("model-opt-0").map(|(r, _)| r).expect("presented");
    assert!((landed[1] - first_top).abs() < 1.0, "reduced motion drops without a glide: {landed:?} vs first slot top {first_top}");
}

#[test]
fn alt_down_moves_the_active_favourite_and_keeps_it_active() {
    let mut rt = picker_runtime(picker_state(false), false);
    assert_eq!(rt.state.picker.as_ref().map(|p| p.active), Some(0), "the current favourite starts active");
    rt.key(KeyEvent { key: Key::Down, mods: Mods { alt: true, ..Default::default() } });
    settle(&mut rt, 4);
    assert_eq!(favorites(&rt.state), vec![FAV_B, FAV_A, FAV_C], "Alt+Down swaps the favourite down");
    assert_eq!(rt.state.picker.as_ref().map(|p| p.active), Some(1), "the active row follows the moved favourite");
    rt.key(KeyEvent { key: Key::Up, mods: Mods { alt: true, ..Default::default() } });
    settle(&mut rt, 4);
    assert_eq!(favorites(&rt.state), vec![FAV_A, FAV_B, FAV_C], "Alt+Up moves it back: the door swings both ways");
}

#[test]
fn moved_favourites_keeps_bounds_and_is_a_no_op_at_the_edges() {
    use crate::start_extras_ui::moved_favorites;
    let favs: Vec<String> = vec!["a/one".into(), "a/two".into(), "a/three".into()];
    assert_eq!(moved_favorites(&favs, 0, 2), vec!["a/two", "a/three", "a/one"]);
    assert_eq!(moved_favorites(&favs, 2, 0), vec!["a/three", "a/one", "a/two"]);
    assert_eq!(moved_favorites(&favs, 1, 1), favs);
    assert_eq!(moved_favorites(&favs, 9, 0), favs);
    assert_eq!(moved_favorites(&favs, 0, 9), favs);
}

// ------------------------------------------------------------------ loopback save

fn read_request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut input = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        let count = socket.read(&mut chunk).expect("request bytes");
        assert!(count > 0);
        input.extend_from_slice(&chunk[..count]);
        let Some(split) = input.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let len = String::from_utf8_lossy(&input[..split]).lines()
            .find_map(|line| line.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap()))
            .unwrap_or(0);
        break split + len;
    };
    while input.len() < end {
        let count = socket.read(&mut chunk).unwrap();
        input.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8(input[..end].to_vec()).unwrap()
}

#[test]
fn a_favourite_drop_saves_the_exact_model_prefs_order_over_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let expected = vec![FAV_B.to_string(), FAV_C.to_string(), FAV_A.to_string()];
    let reply_expected = expected.clone();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let request = read_request(&mut socket);
        tx.send(request).unwrap();
        let mut server = serde_json::to_value(crate::settings_ui::sample_draft().view().server).unwrap();
        server["values"]["modelPrefs"] = serde_json::json!({
            "pi": { "favorites": reply_expected, "hidden": [], "custom": [] }
        });
        let body = serde_json::to_string(&server).unwrap();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });

    let mut s = picker_state(false);
    s.base = Some(base);
    // The one-off metadata read (bootstrap+settings) must not spend the fixture's one accept.
    s.settings_kicked = true;
    let mut rt = picker_runtime(s, false);
    let release = drag_first_favourite_to_third(&mut rt);
    rt.pointer_up(release.0, release.1);
    // Pump the poll until the settings reply lands in the local maps.
    let deadline = Instant::now() + Duration::from_secs(15);
    while favorites(&rt.state) != expected && Instant::now() < deadline {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(favorites(&rt.state), expected, "the server's saved order replaces the local map");
    drop(rt);
    server.join().expect("fixture server finished");
    let request = rx.recv_timeout(Duration::from_secs(5)).expect("the fixture saw the save");
    assert!(request.starts_with("PUT /api/settings "), "the save is the settings route: {}", request.lines().next().unwrap_or_default());
    let split = request.find("\r\n\r\n").unwrap() + 4;
    let body: serde_json::Value = serde_json::from_str(&request[split..]).expect("JSON body");
    assert_eq!(body, serde_json::json!({ "modelPrefs": { "harness": "pi", "favorites": expected, "hidden": [], "custom": [] } }), "the exact modelPrefs patch the web sends");
}

#[test]
fn taking_off_the_last_favourite_is_saved_and_shown() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        read_request(&mut socket);
        // The server leaves out a harness with nothing set, so its answer is an empty map.
        let mut server = serde_json::to_value(crate::settings_ui::sample_draft().view().server).unwrap();
        server["values"]["modelPrefs"] = serde_json::json!({});
        let body = serde_json::to_string(&server).unwrap();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    let mut s = picker_state(false);
    s.base = Some(base);
    s.settings_kicked = true;
    let only = ModelPrefs { favorites: vec![FAV_A.into()], hidden: vec![], custom: vec![] };
    s.start.model_prefs.insert("pi".into(), only.clone());
    s.model_prefs.insert("pi".into(), only);
    let mut rt = picker_runtime(s, false);
    rt.update(|s, _| crate::picker_ui::save_pref(s, crate::picker_ui::PrefEdit::Favorite, FAV_A));
    let deadline = Instant::now() + Duration::from_secs(15);
    while rt.state.prefs_rx.is_some() && Instant::now() < deadline {
        rt.update(|s, tx| { crate::poll(s, 0.016, tx); });
        std::thread::sleep(Duration::from_millis(2));
    }
    server.join().expect("fixture server finished");
    assert_eq!(rt.state.picker.as_ref().and_then(|p| p.prefs_error.clone()), None);
    assert!(favorites(&rt.state).is_empty(), "the star is off");
}
