//! Runtime proofs for the request card's queue and keys (`ApprovalStack.tsx`): the front card alone
//! with its queued sheets behind it and the strip's count, Approve taking focus on arrival, and the
//! arrow-key walk between Deny and Approve.

use super::*;
use rune::{Key, KeyEvent, Mods, Runtime};

fn runtime(s: State) -> Runtime<State> {
    runtime_at(s, 1280.0, 800.0)
}

fn runtime_at(s: State, width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt
}

/// The `ask` fixture (one approval) with two more queued behind it.
fn queued_state() -> State {
    let mut s = State::new();
    s.player.no_stream = true;
    assert!(s.load_fixture("ask"));
    let front = s.requests[0].clone();
    for (id, title) in [("q2", "Allow tool: write"), ("q3", "Allow tool: bash")] {
        let mut next = front.clone();
        next.id = id.into();
        next.title = title.into();
        s.requests.push(next);
    }
    s
}

fn text_of(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).and_then(|e| e.text)
}

fn focused_key(rt: &Runtime<State>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key)
}

/// The minimal valid image attachment; no file or network is needed for draft preservation.
fn pending_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut bytes), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&[200, 200, 200, 200]).expect("png data");
    }
    bytes
}

fn key(k: Key) -> KeyEvent {
    KeyEvent { key: k, mods: Mods::default() }
}

#[test]
fn at_phone_width_the_decisions_and_subject_stay_inside_the_card() {
    let rt = runtime_at(queued_state(), 390.0, 844.0);
    let rect_of = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing {key}"));
    let card = rect_of("req-q1");
    let approve = rect_of("btn-approve");
    assert!(approve[0] + approve[2] <= card[0] + card[2] - 12.0, "Approve ends inside the card's inset: approve={approve:?} card={card:?}");
    // The subject line wraps inside its box instead of running out of the card's right edge.
    let subject = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("The fake agent wants to read README.md")).unwrap_or_else(|| panic!("subject drawn"));
    assert!(subject.rect[0] + subject.rect[2] <= card[0] + card[2] - 12.0, "subject stays inside the card: {:?}", subject.rect);
    // A phone without the standing rail gives the request card the full column: the subject
    // still wraps inside the card's insets instead of using a fixed 285px desktop share.
    assert!(subject.rect[2] < card[2] - 40.0, "subject wrapped inside the card: {:?} card {:?}", subject.rect, card);
}

#[test]
fn approval_actions_use_decision_and_quiet_metrics_not_the_card_button() {
    let rt = runtime(queued_state());
    for (key, width, height, weight) in [("btn-approve", 91.36, 38.0, 650.0), ("btn-deny", 69.71, 38.0, 600.0), ("btn-reason", 103.09, 32.0, 500.0)] {
        let button = rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} drawn"));
        assert!(button.radius == 8.0, "{key} has the web's control radius: {}", button.radius);
        assert!((button.rect[2] - width).abs() <= 4.0 && (button.rect[3] - height).abs() <= 0.5, "{key} {width}×{height} (± font raster): {:?}", button.rect);
        let label = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains(&format!("{key}/"))).unwrap_or_else(|| panic!("{key} label"));
        assert_eq!(label.text_style.as_ref().map(|s| s.weight), Some(weight));
    }
}

#[test]
fn plan_and_transcript_actions_keep_their_existing_card_metrics() {
    let mut rt = runtime(question_state());
    // No unconditional wait counter when expires_at is None.
    assert!(rt.elements().iter().all(|e| e.text.as_deref() != Some("5s")), "no elapsed wait counter drawn on untimed question");
    let dismiss = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("req-dismiss")).expect("quiet question dismiss");
    assert_eq!(dismiss.rect[3], 28.0, "Dismiss uses web .btn-small height");
    assert_eq!(dismiss.radius, 8.0);
    let dismiss_texts: Vec<_> = rt.elements().into_iter().filter(|e| e.role == "text" && e.text.as_deref() == Some("Dismiss") && e.path.contains("req-dismiss/")).map(|e| (e.path.clone(), e.rect, e.text_style.clone())).collect();
    assert!(!dismiss_texts.is_empty(), "quiet dismiss has an own drawn label");
    let mut s = State::new();
    s.player.no_stream = true;
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/planned.json")));
    rt.update(|s2, _| *s2 = s);
    settle(&mut rt);
    for key in ["btn-implement", "btn-revise"] {
        let button = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).expect("plan card button");
        assert_eq!(button.radius, 8.0, "plan card uses web .btn-small radius");
        assert_eq!(button.rect[3], 28.0, "plan card uses web .btn-small height");
        let label = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains(&format!("{key}/"))).expect("plan label");
        assert_eq!(label.text_style.as_ref().map(|s| s.weight), Some(500.0));
    }
    let implement = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-implement")).expect("implement");
    assert_eq!(implement.fill, rt.state.theme.text, "plan Implement uses contrast fill (--text), not accent");
}

#[test]
fn described_question_shows_chip_and_headline_without_mono_detail_box() {
    let mut s = State::new();
    s.player.no_stream = true;
    s.requests = vec![crate::fixture::question_described()];
    let rt = runtime(s);
    assert_eq!(text_of(&rt, "req-label").as_deref(), None);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Settings") && e.path.contains("req-label/")), "short title renders as strip chip");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Should the theme and the text size both move into config.yml?")), "message promoted to headline");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Every device gets the same look.")), "option detail rendered");
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"), "first choice focused when none is recommended");
}

#[test]
fn secret_and_form_requests_use_a_single_stop_and_web_button_sizes() {
    for scene in ["secret-question", "form-question"] {
        for width in [1280.0, 390.0] {
            let mut s = State::new();
            s.player.no_stream = true;
            s.requests = vec![if scene == "form-question" { crate::fixture::form_request() } else { crate::fixture::secret_request() }];
            if scene == "form-question" {
                s.request_drafts.form_source.insert("fq1".into(), crate::request_ui::FormSource::Ready(awui_view::interaction_form::parse_native_form(crate::fixture::FAKE_FORM_HTML)));
            }
            let rt = runtime_at(s, width, 844.0);
            // Only one Stop button lives on input and form cards (in the actions row, never the strip).
            assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("req-stop")), "{scene} {width}: no strip Stop button");
            let control = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{scene} {width} {key}"));
            let (cancel_key, submit_key, stop_key) = if scene == "form-question" { ("btn-form-cancel", "btn-form-submit", "req-form-stop") } else { ("btn-input-cancel", "btn-input-submit", "req-input-stop") };
            assert_eq!(control(stop_key).rect[3], 34.0);
            assert_eq!(control(stop_key).radius, 8.0);
            assert_eq!(control(submit_key).radius, 8.0);
            if scene == "form-question" {
                assert_eq!(control(cancel_key).rect[3], 32.0);
                assert_eq!(control(submit_key).rect[3], 32.0);
                let submit = control(submit_key).rect;
                assert!(submit[0] + submit[2] <= width - 22.0, "form Submit stays in the card's right inset at {width}: {submit:?}");
                assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("form-other-t1")), "multi-checkbox group offers Other input");
            } else {
                assert_eq!(control(cancel_key).rect[3], 34.0);
                assert_eq!(control(submit_key).rect[3], 34.0);
                assert_eq!(control(submit_key).fill, rt.state.theme.text, "input Submit uses contrast fill (--text), not accent");
            }
        }
    }
}

#[test]
fn add_reason_focuses_the_denial_note_and_enter_submits_text_input() {
    let mut rt = runtime(queued_state());
    rt.click("btn-reason");
    settle(&mut rt);
    assert!(rt.state.request_drafts.reason_open.contains("q1"));
    assert!(rt.state.request_drafts.reasons.get("q1").is_some_and(|e| e.focused), "denial reason takes focus when opened");
    let mut s = State::new();
    s.player.no_stream = true;
    s.requests = vec![crate::fixture::secret_request()];
    let mut rt2 = runtime(s);
    rt2.key(key(Key::Enter));
    settle(&mut rt2);
    assert!(rt2.state.requests.is_empty(), "Enter submits the text/secret request");
    assert!(rt2.state.request_drafts.folded.is_some());
}

#[test]
fn queued_approvals_draw_one_card_with_two_sheets_and_the_count() {
    let rt = runtime(queued_state());
    // The front card, and only it: the queued requests' own titles never draw.
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q1")), "front card drawn");
    for title in ["Allow tool: write", "Allow tool: bash"] {
        assert!(rt.elements().iter().all(|e| e.text.as_deref() != Some(title)), "{title} stays queued, undrawn");
    }
    // Two sheets behind it, each lifted above the card's top edge, the second higher and fainter.
    let card = rt.presented("req-q1").expect("card presented").0;
    let sheet1 = rt.presented("req-sheet-1-q1").expect("first sheet presented").0;
    let sheet2 = rt.presented("req-sheet-2-q1").expect("second sheet presented").0;
    assert!(sheet1[1] < card[1] && sheet2[1] < sheet1[1], "sheets step up behind the card: {sheet1:?} {sheet2:?} under {card:?}");
    assert_eq!(text_of(&rt, "req-more").as_deref(), Some("2 more"));
}

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..4 {
        rt.frame(0.0);
    }
}

#[test]
fn arrows_walk_between_deny_and_approve_from_the_autofocused_approve() {
    let mut rt = runtime(queued_state());
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-approve"), "Approve takes focus when the card arrives");
    // Every arrow hands the focus to the other decision; modified arrows never move it.
    rt.key(key(Key::Down));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"));
    rt.key(KeyEvent { key: Key::Right, mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"), "Ctrl+Right keeps the focus");
    rt.key(key(Key::Left));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-approve"));
    rt.key(key(Key::Up));
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-deny"));
}

fn question_state() -> State {
    let mut s = State::new();
    s.player.no_stream = true;
    assert!(s.load_fixture("quiz"), "quiz fixture loads");
    s
}

fn pressed(rt: &mut Runtime<State>, k: Key) {
    rt.key(key(k));
    settle(rt);
}

#[test]
fn arrows_walk_the_choices_with_wrap_from_the_recommended_row() {
    let mut rt = runtime(question_state());
    // The recommended choice (the first row here) holds the focus when the card arrives.
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"), "the recommended choice takes focus");
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-1"));
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"));
    pressed(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"), "Down wraps to the first row");
    pressed(&mut rt, Key::Up);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"), "Up wraps to the last row");
    // A modified arrow never moves the focus.
    rt.key(KeyEvent { key: Key::Down, mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-2"), "Ctrl+Down keeps the focus");
}

#[test]
fn a_digit_answers_and_folds_the_card() {
    let mut rt = runtime(question_state());
    assert_eq!(focused_key(&rt).as_deref(), Some("choice-0"));
    // Ctrl+2 names nothing: the card stays.
    rt.key(KeyEvent { key: Key::Text("2".into()), mods: Mods { ctrl: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "Ctrl+2 does not answer");
    // Plain 2 picks GPUI, and the answered card folds to its one quiet line.
    pressed(&mut rt, Key::Text("2".into()));
    assert!(rt.elements().iter().all(|e| e.exiting || e.key.as_deref() != Some("req-q2")), "the card is answered");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Chose \u{201c}GPUI\u{201d}: Which toolkit should the native client use? (1/2)")), "the fold names the pick: {:?}", rt.elements().iter().filter_map(|e| e.text.clone()).collect::<Vec<_>>());
}

#[test]
fn clicking_a_choice_answers_and_folds_the_card() {
    let mut rt = runtime(question_state());
    rt.click("choice-1");
    settle(&mut rt);
    assert!(rt.elements().iter().all(|e| e.exiting || e.key.as_deref() != Some("req-q2")), "the card is answered by the click");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Chose \u{201c}GPUI\u{201d}: Which toolkit should the native client use? (1/2)")), "the click folds the card too");
}

#[test]
fn answering_the_front_card_brings_the_next_one_forward() {
    let mut rt = runtime(queued_state());
    rt.click("btn-approve");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "the second request's card comes forward");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-sheet-1-q2")), "one sheet now stands behind it");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("req-sheet-2-q2")), "no second sheet remains");
    assert_eq!(text_of(&rt, "req-more").as_deref(), Some("1 more"));
}

fn front_card(rt: &Runtime<State>) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.role == "group" && e.key.as_deref().is_some_and(|k| k.starts_with("req-")) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("front request card drawn"))
}

#[test]
fn a_request_arriving_while_typing_keeps_text_selection_and_image_then_hands_focus_back() {
    let mut s = State::new();
    s.player.no_stream = true;
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    let mut rt = runtime(s);
    let png = pending_png();
    rt.update(|s, _| {
        crate::composer_images::add_image_from_bytes(s, "image/png", &png, Some(1.0), Some(1.0));
        s.draft.set_selection(4, 10);
        s.draft.focused = true;
        s.load_fixture("ask");
    });
    settle(&mut rt);
    let selection = (rt.state.draft.anchor, rt.state.draft.focus);
    let text = rt.state.draft.text.clone();
    assert!(text.contains("[Image #1]"), "the selected text is still part of the draft");
    assert!(!rt.state.requests.is_empty(), "the ask reached state");
    assert!(rt.elements().iter().all(|e| e.exiting || e.key.as_deref() != Some("composer-input")), "the arriving request replaces the visible input");
    assert_eq!((rt.state.draft.anchor, rt.state.draft.focus), selection);
    assert!(!rt.state.draft.focused);
    let ids: Vec<_> = rt.state.requests.iter().map(|r| r.id.clone()).collect();
    rt.update(|s, tx| {
        for id in ids { s.fold_answer_with(&id, crate::session::Answer::Approve); s.answer_request(&id, crate::session::Answer::Approve); }
        crate::request_ui::focus_front(s, tx);
    });
    for _ in 0..20 { rt.frame(0.0); }
    assert!(rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some("composer-input")), "typed field restored after the last answer");
    assert!(rt.state.draft.focused);
    assert_eq!(focused_key(&rt).as_deref(), Some("input"), "the restored editor owns focus, not merely its wrapper or model");
    assert_eq!((rt.state.draft.anchor, rt.state.draft.focus), selection, "the original selection came back with focus");
    assert_eq!(rt.state.composer.images.len(), 1);
    assert_eq!(rt.state.composer.refs.len(), 1);
    assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("folded-"))), "answered request leaves its quiet fold above the input");
}

#[test]
fn a_pending_request_replaces_the_input_and_hands_focus_back_after_the_last_answer() {
    let mut s = queued_state();
    s.draft = rune::TextEdit::new("keep these unsent words");
    s.player.no_stream = true;
    let mut rt = runtime_at(s, 1280.0, 800.0);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "the request card replaces the input");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-card")), "no second composer card sits below the request");
    let stack = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("status-island")).map(|e| e.rect).unwrap_or_else(|| panic!("status island drawn"));
    let card = front_card(&rt);
    assert!(stack[1] + stack[3] <= card[1] + 1.0, "status comes before the request, as the web's StatusStack does: {stack:?} {card:?}");
    rt.update(|s, tx| {
        let ids: Vec<String> = s.requests.iter().map(|r| r.id.clone()).collect();
        for id in ids { s.answer_request(&id, crate::session::Answer::Approve); }
        // The poll's focus hand-back, applied when the last card leaves.
        crate::request_ui::focus_front(s, tx);
    });
    assert!(rt.state.draft.focused, "focus_front hands focus back to the unsent draft");
    for _ in 0..20 { rt.frame(0.0); }
    assert!(rt.state.requests.is_empty(), "every request is answered");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-input")), "the input returns once the last answer lands");
    assert!(rt.state.draft.focused, "the composer takes focus back after the last answer");
    assert_eq!(focused_key(&rt).as_deref(), Some("input"), "the real inner editor, not only its wrapper, receives focus");

    assert_eq!(rt.state.draft.text, "keep these unsent words", "the unsent words survive the request");
}

#[test]
fn at_phone_width_the_request_rests_on_the_floor_without_a_second_stop() {
    let mut rt = runtime_at(queued_state(), 390.0, 844.0);
    for _ in 0..24 { rt.frame(1.0 / 60.0); }
    let card = front_card(&rt);
    assert!((card[0] - 8.0).abs() <= 1.0 && (card[2] - 374.0).abs() <= 1.0, "the card fills the phone gutter: {card:?}");
    let reason = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-reason")).map(|e| e.rect).expect("reason action");
    let deny = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-deny")).map(|e| e.rect).expect("Deny");
    let approve = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-approve")).map(|e| e.rect).expect("Approve");
    // At 390 px the web's 344 px action row keeps Add reason…, Deny and Approve on one line without overlap.
    assert!(reason[0] + reason[2] + 8.0 <= deny[0], "reason clears Deny horizontally at 390 px: reason={reason:?} deny={deny:?}");
    assert!(reason[1] < approve[1] + approve[3] && reason[1] + reason[3] > approve[1], "Add reason… shares the row with Deny/Approve at 390 px: reason={reason:?} approve={approve:?}");
    assert_eq!(deny[1], approve[1], "the two decisions remain on one row");
    assert!(rt.elements().iter().all(|e| e.text.as_deref() != Some("2s")), "no elapsed wait counter drawn on untimed approval");
    let wide_rt = runtime_at(queued_state(), 500.0, 844.0);
    let reason_y = wide_rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-reason")).map(|e| e.rect[1]);
    let deny_y = wide_rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-deny")).map(|e| e.rect[1]);
    let reason = wide_rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-reason")).map(|e| e.rect).expect("reason at wide width");
    let deny = wide_rt.elements().into_iter().find(|e| e.key.as_deref() == Some("btn-deny")).map(|e| e.rect).expect("Deny at wide width");
    assert!(reason_y.expect("has y") < deny_y.expect("has y") + deny[3] && reason[1] + reason[3] > deny[1], "one action row overlaps, even though the quiet action's centre differs");
    assert!((card[1] + card[3] - 836.0).abs() <= 1.5, "the card rests on the floor: {card:?}");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "no input below a waiting request on a phone");
    let stop = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("req-stop")).map(|e| e.rect).unwrap_or_else(|| panic!("the request's one Stop"));
    assert!(stop[1] >= card[1] && stop[1] + stop[3] <= card[1] + card[3] + 1.0, "the only Stop belongs to the card: {stop:?} {card:?}");
}

#[test]
fn denying_a_request_folds_it_and_brings_the_input_back() {
    let mut rt = runtime(queued_state());
    rt.click("btn-deny");
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("req-q2")), "the next queued card comes forward");
    assert!(rt.state.request_drafts.folded.is_some(), "the denied card is kept as a quiet fold while the next one leads");
    rt.update(|s, _| { let ids: Vec<String> = s.requests.iter().map(|r| r.id.clone()).collect(); for id in ids { s.answer_request(&id, crate::session::Answer::Approve); } });
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("folded-"))), "the fold returns as a quiet line once no request waits");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-input")), "the field returns with no requests left");
}

#[test]
fn answered_request_fades_on_the_poll_clock_and_expires_without_another_event() {
    let mut rt = runtime(queued_state());
    rt.update(|s, _| {
        let ids: Vec<_> = s.requests.iter().map(|r| r.id.clone()).collect();
        for id in ids {
            s.fold_answer_with(&id, crate::session::Answer::Approve);
            s.answer_request(&id, crate::session::Answer::Approve);
        }
    });
    let (fold, at) = rt.state.request_drafts.folded.as_ref().unwrap();
    let key = format!("folded-{}", fold.id);
    let start = *at;
    for _ in 0..160 {
        rt.frame(1.0 / 60.0);
        let age = rt.state.now - start;
        if age >= 2.6 {
            assert!(rt.state.request_drafts.folded.is_none(), "expired at age {age}");
            assert!(rt.presented(&key).is_none(), "no second exit after the timed fade");
            return;
        }
        if age >= 2.3 {
            let alpha = rt.presented(&key).expect("fold stays mounted during fade").1;
            let expected = 1.0 - crate::motion_presence_tests::ease_out(age - 2.3, 0.3);
            assert!((alpha - expected).abs() < 0.01, "age {age}: expected {expected}, saw {alpha}");
        }
    }
    panic!("the poll clock never reached expiry");
}

#[test]
fn stopping_from_the_request_keeps_the_card_and_does_not_add_a_second_stop() {
    let mut rt = runtime(queued_state());
    rt.click("req-stop");
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("btn-approve")), "a stop waits for the harness to settle the request, so the card stays");
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("composer-input")), "no composer Stop appears under it");
}
