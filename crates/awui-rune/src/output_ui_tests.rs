//! Runtime proof for the full-output sheet (B01): it opens inside narrow windows
//! without an inverted width clamp, wraps long unbroken output inside the card,
//! scrolls, copies, and closes with focus back on its trigger.

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::State;

fn state_with_output(output: Option<&str>) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    let mut record: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/longlog.json"))).unwrap();
    if let Some(output) = output {
        record["items"][1]["output"] = serde_json::Value::String(output.to_string());
    }
    s.load_record(&record.to_string());
    if let Some(process) = &s.turns[0].process {
        let id = process.id.clone();
        s.open.insert(format!("proc-{id}"));
    }
    s.open.insert("call-fake-long-1".into());
    s
}

fn runtime(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.on_key = Some(crate::on_key);
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

fn by_key(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn settle(rt: &mut Runtime<State>, frames: usize) {
    for _ in 0..frames { rt.frame(1.0 / 60.0); }
}

#[test]
fn output_sheet_fits_every_window_width_including_the_old_clamp_boundary() {
    for width in [390.0, 663.0, 664.0, 665.0] {
        let mut s = state_with_output(None);
        s.output_full = Some("fake-long-1".into());
        let rt = runtime(s, width, 844.0);
        let room = by_key(&rt, "output-full-room");
        assert!(room.rect[0] >= 0.0 && room.rect[0] + room.rect[2] <= width + 0.5, "output sheet fits {width}: {:?}", room.rect);
        let body = by_key(&rt, "output-full-body");
        assert!(body.rect[0] + body.rect[2] <= room.rect[0] + room.rect[2] + 0.5, "body stays inside the card at {width}: {:?}", body.rect);
        let text = by_key(&rt, "full-output-text");
        assert!(text.rect[0] >= room.rect[0] && text.rect[0] + text.rect[2] <= room.rect[0] + room.rect[2] + 0.5, "output text stays inside the card at {width}: {:?}", text.rect);
    }
}

#[test]
fn output_sheet_uses_the_web_dialog_cap_on_a_desktop() {
    let mut s = state_with_output(None);
    s.output_full = Some("fake-long-1".into());
    let rt = runtime(s, 1280.0, 800.0);
    assert_eq!(by_key(&rt, "output-full-room").rect[2], 480.0, "web keeps a 480 px sheet rather than 78% of the window");
}

#[test]
fn resizing_an_open_output_sheet_keeps_it_inside_the_window() {
    let mut s = state_with_output(None);
    s.output_full = Some("fake-long-1".into());
    let mut rt = runtime(s, 1280.0, 800.0);
    rt.set_viewport((390.0, 844.0), 2.0);
    settle(&mut rt, 2);
    let room = by_key(&rt, "output-full-room");
    assert!(room.rect[0] >= 0.0 && room.rect[0] + room.rect[2] <= 390.5, "shrinking keeps the card in the window: {:?}", room.rect);
    rt.set_viewport((1280.0, 800.0), 2.0);
    settle(&mut rt, 2);
    let room = by_key(&rt, "output-full-room");
    assert!(room.rect[0] >= 0.0 && room.rect[0] + room.rect[2] <= 1280.5, "growing keeps the card in the window: {:?}", room.rect);
}

#[test]
fn long_unbroken_output_wraps_inside_the_card_and_scrolls() {
    let long = "x".repeat(600) + "\n" + &(1..=120).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let mut s = state_with_output(Some(&long));
    s.output_full = Some("fake-long-1".into());
    let mut rt = runtime(s, 390.0, 844.0);
    let room = by_key(&rt, "output-full-room");
    let text = by_key(&rt, "full-output-text");
    assert!(text.rect[0] + text.rect[2] <= room.rect[0] + room.rect[2] + 0.5, "long unbroken line wraps inside the card: text {:?} room {:?}", text.rect, room.rect);
    assert!(text.rect[3] > 0.0, "the output has height");
    let scroll = rt.scroll_max_f64("output-full-scroll").expect("the output sheet scrolls");
    assert!(scroll.1 > 0.0, "long output has a vertical scroll range: {scroll:?}");
    rt.update(|_, tx| tx.scroll_to_y("output-full-scroll", 80.0));
    settle(&mut rt, 2);
    assert_eq!(rt.scroll_offset_f64("output-full-scroll").map(|offset| offset.1), Some(80.0), "the sheet reaches a scrolled offset");
}

#[test]
fn output_sheet_copy_clipboard_and_close_return_focus() {
    let clipboard = rune::clipboard::memory();
    let whole = (1..=50).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let mut s = state_with_output(Some(&whole));
    s.output_full = None;
    let mut rt = runtime(s, 390.0, 844.0);
    rt.use_clipboard(&clipboard);
    rt.focus_by_role("button", "Show full output");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("output-open-fake-long-1") && e.focused), "the trigger starts focused");
    rt.update(|s, _| s.output_full = Some("fake-long-1".into()));
    settle(&mut rt, 4);
    assert_eq!(rt.state.output_full.as_deref(), Some("fake-long-1"), "the output sheet opens");

    rt.click("text-full-output-copy-fake-long-1");
    rt.frame(0.02);
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some(whole.as_str()));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("text-full-output-copy-fake-long-1") && e.label.as_deref() == Some("Copied")), "Copy confirms");

    // Escape closes and returns focus to the button that opened it.
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    settle(&mut rt, 4);
    assert_eq!(rt.state.output_full, None, "Escape closes the sheet");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("output-open-fake-long-1") && e.focused), "Escape returns focus to the trigger");

    // Reopen, then close by the Close button; focus returns too.
    rt.update(|s, _| s.output_full = Some("fake-long-1".into()));
    settle(&mut rt, 4);
    assert_eq!(rt.state.output_full.as_deref(), Some("fake-long-1"));
    rt.click("output-full-close");
    settle(&mut rt, 4);
    assert_eq!(rt.state.output_full, None, "Close closes the sheet");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("output-open-fake-long-1") && e.focused), "Close returns focus to the trigger");
}
