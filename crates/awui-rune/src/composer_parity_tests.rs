//! Runtime proofs for the daily-chat composer geometry (P06–P10): the web textarea's line
//! metrics, multiline growth, empty heights, send states and width tiers.

use rune::{Runtime, TextEdit};

use crate::State;

fn start_runtime(mut s: State) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    crate::start_ui::scene(&mut s);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

fn settle(rt: &mut Runtime<State>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }

fn el(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} is drawn"))
}

#[test]
fn start_field_is_a_two_line_textarea_that_grows_and_wraps_inside_the_card() {
    let mut rt = start_runtime(State::new());
    let card = el(&rt, "composer-card");
    let input = el(&rt, "composer-input");
    assert!((input.rect[3] - 53.0).abs() <= 1.0, "start field is the web's 52–53 px textarea: {:?}", input.rect);
    assert!((card.rect[3] - 121.0).abs() <= 1.5, "empty start card is 121 px: {:?}", card.rect);
    assert!(input.rect[0] >= card.rect[0] + 12.0 && input.rect[0] + input.rect[2] <= card.rect[0] + card.rect[2] - 12.0, "field stays inside the card inset: {:?} in {:?}", input.rect, card.rect);

    // Three explicit lines grow the textarea by one line each.
    rt.update(|s, _| {
        let mut draft = TextEdit::new("first line\nsecond line\nthird line");
        draft.set_caret(10);
        s.draft = draft;
    });
    settle(&mut rt);
    let three = el(&rt, "composer-input");
    assert!(three.rect[3] > 70.0 && three.rect[3] < 95.0, "three lines grow the field: {:?}", three.rect);

    // A long unbroken line wraps inside the field's measure instead of overflowing the card.
    rt.update(|s, _| {
        s.draft = TextEdit::new(&"x".repeat(400));
    });
    settle(&mut rt);
    let wrapped = el(&rt, "composer-input");
    let card = el(&rt, "composer-card");
    assert!(wrapped.rect[2] <= card.rect[2], "wrapped field stays in the card width");
    assert!(wrapped.rect[3] > 53.0 && wrapped.rect[3] < 260.0, "long wrapped text grows and caps under 260: {:?}", wrapped.rect);
}

fn chat_state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "parity", serde_json::json!({
        "chatId": "parity", "sessionId": "fake:parity", "harnessId": "fake", "status": "idle", "title": "hello there",
        "items": [], "pending": [], "capabilities": {"supportsQueueEdit":true}, "config": {},
        "workspace": { "id": "ws", "path": "/workspace/demo", "name": "demo" }
    })));
    s.apply_session();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    s
}

fn chat_runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

#[test]
fn panel_status_recap_and_queue_keep_their_genuine_wrapped_text() {
    let mut s = chat_state();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/ask.json")));
    s.status_place = awui_api::StatusPlace::Panel;
    s.ctx_open = true;
    s.queued.push(crate::Queued { id: "later".into(), text: "Reconnect the session, preserve the draft and run all of the focused checks".into(), steering: false });
    let mut rt = chat_runtime(s);
    for _ in 0..4 { rt.frame(0.0); }
    assert!(rt.find_by_role("button", "Work recap").is_ok(), "a phone sheet keeps the genuine pending Work recap AND the current Controls");
    let queue_row = el(&rt, "queued-later-0");
    assert!(queue_row.rect[3] > 36.0, "the queued row grows for its wrapping text: {:?}", queue_row.rect);
    let prompt = el(&rt, "queued-later-0__prompt");
    assert_eq!(prompt.text.as_deref(), Some("Reconnect the session, preserve the draft and run all of the focused checks"));
    assert!(prompt.rect[1] + prompt.rect[3] <= queue_row.rect[1] + queue_row.rect[3], "the whole prompt stays within its row");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("edit-later")));
    rt.update(|s, _| s.queue_hover = Some(0));
    rt.frame(0.0);
    let prompt = el(&rt, "queued-later-0__prompt");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("edit-later")), "the queue controls: {:?}", rt.elements().iter().filter(|e| e.role == "button").filter_map(|e| e.label.clone()).collect::<Vec<_>>());
    let edit = el(&rt, "edit-later");
    assert_eq!(edit.label.as_deref(), Some("Edit the queued follow-up"));
    assert_eq!(edit.rect[2], 26.0);
    assert!(prompt.rect[0] + prompt.rect[2] <= edit.rect[0], "the prompt never covers the edit control: {:?} / {:?}", prompt.rect, edit.rect);
    assert!(rt.find_by_role("button", "Send now").is_err(), "web has edit/remove, never an extra Send now");
    // Replacement/edit semantics are exercised by queue_ui tests' loopback write below; this
    // read-only fixture has no server against which an edit could be saved.
    let label = el(&rt, "ctx-questions-head").label.expect("the full permissions heading");
    assert!(label.starts_with("Approval: Allow tool:"), "the compact summary names the pending request: {label}");
}

fn ring_alpha(rt: &Runtime<State>, key: &str) -> Option<f32> {
    rt.presented_pose(key)?.shadows().iter().find(|s| !s.inset && s.spread == 2.0).map(|s| s.color.a)
}


#[test]
fn start_send_is_a_40px_circle_with_disabled_busy_ready_and_keyboard_states() {
    let mut rt = start_runtime(State::new());
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert_eq!((send.rect[2], send.rect[3], send.radius), (40.0, 40.0, 20.0), "Send keeps the 40 px circle");
    assert!(send.disabled && !send.focusable, "empty start blocks Send");
    assert_eq!(send.fill, rt.state.theme.hover(), "disabled Send uses the hover surface, not a translucent accent");
    let glyph = el(&rt, "send-arrow");
    assert_eq!((glyph.rect[2], glyph.rect[3]), (16.0, 16.0), "glyph stays 16 px");

    rt.update(|s, _| { s.draft = TextEdit::new("Hello"); s.draft.focused = false; });
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert!(!send.disabled && send.focusable, "ready Send is live");
    assert_eq!(send.fill, rt.state.theme.accent, "ready Send is the accent face");

    rt.update(|s, _| s.start.busy = true);
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert!(send.disabled, "busy start disables Send");
    assert_eq!(send.fill, rt.state.theme.hover(), "busy uses the quiet disabled face");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sending") && e.rect[2] == 16.0), "busy draws the 16 px spinner mark");

    // Keyboard/pointer focus: the card wears the 2 px accent ring while its editor is focused.
    rt.update(|s, _| s.start.busy = false);
    settle(&mut rt);
    assert_eq!(ring_alpha(&rt, "composer-card"), None, "unfocused composer has no accent ring");
    rt.click("composer-input");
    settle(&mut rt);
    assert!(rt.state.draft.focused, "clicking the editor focuses its model");
    assert_eq!(ring_alpha(&rt, "composer-card"), Some(0.55), "focused composer casts the 2 px 55% accent ring");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("composer-send") && !e.disabled && e.focusable), "typed editor leaves Send ready");
}

#[test]
fn chat_send_has_blocked_ready_stop_stopping_and_focus_states() {
    let mut rt = chat_runtime(chat_state());
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert_eq!((send.rect[2], send.rect[3], send.radius), (40.0, 40.0, 20.0), "chat Send keeps the 40 px circle");
    assert!(send.disabled && !send.focusable, "empty chat blocks Send");
    assert_eq!(send.fill, rt.state.theme.hover(), "disabled chat Send uses hover fill");

    rt.update(|s, _| { s.draft = TextEdit::new("Ship it"); s.draft.focused = true; });
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert!(!send.disabled && send.focusable, "typed chat enables Send");
    assert_eq!(send.fill, rt.state.theme.accent, "ready Send is accent");
    assert_eq!(ring_alpha(&rt, "composer-card"), Some(0.55), "focused chat composer carries the accent ring");

    rt.update(|s, _| s.composer.sending = true);
    settle(&mut rt);
    let send = el(&rt, "composer-send");
    assert!(send.disabled && !send.focusable && send.fill == rt.state.theme.hover(), "sending disables Send quietly");

    rt.update(|s, _| { s.composer.sending = false; s.working = true; s.session.as_mut().unwrap().value["status"] = serde_json::json!("running"); });
    settle(&mut rt);
    let stop = el(&rt, "composer-send");
    assert_eq!(stop.label.as_deref(), Some("Stop the agent"));
    assert!(!stop.disabled && stop.focusable, "working Stop is live");
    assert_eq!((stop.rect[2], stop.rect[3], stop.radius), (40.0, 40.0, 20.0), "Stop keeps the 40 px circle");
    assert_eq!(stop.fill, rt.state.theme.danger.alpha(0.30), "Stop uses the 30% danger wash");
    assert_eq!(stop.border_color.map(|c| (c.a * 100.0).round()), Some(55.0), "Stop wears the 55% danger border");
    let stop_icon = el(&rt, "stop");
    assert_eq!(stop_icon.rect[2], 14.0, "Stop glyph is 14 px");

    rt.update(|s, _| s.session.as_mut().unwrap().value["status"] = serde_json::json!("stopping"));
    settle(&mut rt);
    let stopping = el(&rt, "composer-send");
    assert!(stopping.disabled && !stopping.focusable, "stopping disables Stop");
    assert_eq!(stopping.fill, rt.state.theme.hover(), "stopping uses the quiet disabled face");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sending") && e.rect[2] == 14.0), "stopping draws the 14 px spinner");
}

#[test]
fn the_running_row_obeys_the_setting_and_keeps_stop_separate() {
    let mut rt = chat_runtime(chat_state());
    settle(&mut rt);
    rt.update(|s, _| {
        s.working = true;
        s.followup_mode = Some(awui_api::FollowupMode::Queue);
        s.draft = rune::TextEdit::new("Later");
        s.session.as_mut().unwrap().value["capabilities"] = serde_json::json!({"supportsSteer":true,"supportsFollowUp":true});
    });
    settle(&mut rt);
    assert_eq!(el(&rt, "seg-running-send").label.as_deref(), Some("Queue (follow-up)"));
    assert_eq!(el(&rt, "composer-send").label.as_deref(), Some("Stop the agent"));
    assert_eq!(el(&rt, "seg-send-more").label.as_deref(), Some("More send actions"));
    let (primary, caret, arrow, label) = (el(&rt, "seg-running-send"), el(&rt, "seg-send-more"), el(&rt, "running-send-arrow"), el(&rt, "running-send-label"));
    assert_eq!((primary.rect[3], caret.rect[3]), (32.0, 32.0), "primary and icon-only caret share the web pill height");
    assert!(caret.text.as_deref().is_none_or(str::is_empty), "the caret's accessible name is not visible text");
    assert!(label.rect[0] >= arrow.rect[0] + arrow.rect[2] + 6.0, "arrow precedes the one-line label with a 6px gap: {arrow:?} {label:?}");
    assert_eq!(el(&rt, "composer-send").rect[3], 40.0, "Stop remains the separate round 40px action, centered vertically by the bar");
    rt.update(|s, _| { s.followup_mode = None; s.session.as_mut().unwrap().value["capabilities"]["supportsSteer"] = serde_json::json!(false); });
    settle(&mut rt);
    assert_eq!(el(&rt, "seg-running-send").label.as_deref(), Some("Queue (follow-up)"));
    rt.update(|s, _| { s.session.as_mut().unwrap().value["capabilities"]["supportsSteer"] = serde_json::json!(true); });
    assert!(rt.state.supports_steer());
    settle(&mut rt);
    assert_eq!(el(&rt, "seg-running-send").label.as_deref(), Some("Steer now"));
    rt.update(|s, _| { s.session.as_mut().unwrap().value["capabilities"]["supportsFollowUp"] = serde_json::json!(false); });
    settle(&mut rt);
    assert_eq!(el(&rt, "seg-running-send").label.as_deref(), Some("Steer now"));
}

#[test]
fn focused_composer_shadow_is_the_float_pair_in_light_and_dark() {
    for light in [false, true] {
        let mut s = chat_state();
        s.theme = if light { crate::theme::Theme::light() } else { crate::theme::Theme::dark() };
        s.kit = crate::kit_for(&s.theme);
        s.draft.focused = true;
        let rt = chat_runtime(s);
        let pose = rt.presented_pose("composer-card").expect("composer pose");
        let outer: Vec<_> = pose.shadows().iter().filter(|s| !s.inset).collect();
        let strength = if light { 0.2 } else { 0.4 };
        assert!(outer.iter().any(|sh| sh.y == 2.0 && sh.blur == 6.0 && (sh.color.a - strength).abs() < 1e-4), "focused card has the float near shadow ({light}): {outer:?}");
        assert!(outer.iter().any(|sh| sh.y == 16.0 && sh.blur == 40.0 && (sh.color.a - strength * 1.4).abs() < 1e-4), "focused card has the float far shadow ({light}): {outer:?}");
        assert!(outer.iter().any(|sh| sh.spread == 2.0 && (sh.color.a - 0.55).abs() < 1e-4), "focused card ring stays accent 55% ({light})");
    }
}

#[test]
fn start_joined_pill_joins_harness_model_and_effort_with_web_metrics() {
    let rt = start_runtime(State::new());
    let (pill, agent, model, effort) = (el(&rt, "start-pill"), el(&rt, "start-agent"), el(&rt, "start-model"), el(&rt, "start-effort"));
    for (name, e) in [("pill", &pill), ("harness", &agent), ("model", &model), ("effort", &effort)] { assert_eq!(e.rect[3], 32.0, "{name} is 32 px high"); }
    for (left, right) in [(&agent, &model), (&model, &effort)] {
        assert!((right.rect[0] - (left.rect[0] + left.rect[2])).abs() <= 0.5, "the segments meet: {:?} {:?}", left.rect, right.rect);
    }
    assert!(((effort.rect[0] + effort.rect[2]) - (pill.rect[0] + pill.rect[2])).abs() <= 0.5, "the capsule ends with its last segment");
    assert_eq!(pill.fill, rt.state.theme.hover(), "the capsule has the one resting face");
    for (name, e) in [("harness", &agent), ("model", &model), ("effort", &effort)] { assert_eq!(e.fill, rune::Color::TRANSPARENT, "{name} has no face of its own"); }

    for (key, words) in [("start-agent", "Pi"), ("start-model", "DeepSeek V4.1 Flash"), ("start-effort", "Medium")] {
        let label = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains(key) && e.text.is_some()).expect("the segment's label");
        assert_eq!(label.text.as_deref(), Some(words), "{key} says one thing");
        let style = label.text_style.expect("label style");
        assert_eq!((style.size, style.weight, style.line_height), (13.0, 500.0, 19.5), "{key} uses the row's one label face");
    }

    let permission = el(&rt, "start-permission");
    assert_eq!(permission.rect[3], 32.0);
    let shield = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("shield") && e.path.contains("start-permission")).expect("the permission shield mark");
    assert_eq!((shield.rect[2], shield.rect[3]), (14.0, 14.0));
    let perm_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("start-permission") && e.text.is_some()).expect("the permission word");
    let perm_style = perm_text.text_style.expect("permission text style");
    assert_eq!((perm_style.size, perm_style.weight, perm_style.line_height), (13.0, 500.0, 19.5));
}

#[test]
fn chat_pill_joins_harness_model_and_effort_at_32px() {
    let mut s = chat_state();
    s.session.as_mut().unwrap().value["capabilities"]["supportsPermissionMode"] = serde_json::json!(true);
    s.session.as_mut().unwrap().value["config"]["permissionModes"] = serde_json::json!([
        { "id": "ask", "label": "Ask first", "description": "Asks first", "isDefault": true }
    ]);
    s.permission = "ask".into();
    let rt = chat_runtime(s);
    let group = el(&rt, "chip-group");
    let handoff = el(&rt, "handoff-chip");
    let model = el(&rt, "model-chip");
    let effort = el(&rt, "effort-chip");
    let permission = el(&rt, "permission-chip");
    for (name, e) in [("group", &group), ("harness", &handoff), ("model", &model), ("effort", &effort), ("permission", &permission)] {
        assert_eq!(e.rect[3], 32.0, "{name} is 32 px high");
    }
    let settings = el(&rt, "chip-group-settings");
    assert_eq!(group.fill, rt.state.theme.hover(), "the capsule has the one resting face");
    assert_eq!(settings.fill, rune::Color::TRANSPARENT, "the settings group adds none");
    assert_eq!(model.fill, rune::Color::TRANSPARENT, "the model segment drops its own fill");
    assert_eq!(effort.fill, rune::Color::TRANSPARENT, "the effort segment drops its own fill");
    assert!((model.rect[0] - (handoff.rect[0] + handoff.rect[2])).abs() <= 0.5, "model meets the harness segment: handoff {:?} model {:?}", handoff.rect, model.rect);
    assert!((effort.rect[0] - (model.rect[0] + model.rect[2])).abs() <= 0.5, "effort meets the model segment: model {:?} effort {:?}", model.rect, effort.rect);
    assert_eq!(handoff.label.as_deref(), Some("Hand off from Fake to another harness"));
    assert_eq!(effort.label.as_deref(), Some("Effort"));

    let model_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("model-chip") && e.text.is_some()).expect("model words");
    assert!(!model_text.text.as_deref().unwrap_or_default().contains(" · "), "the chat model chip leaves its level to the effort row: {:?}", model_text.text);
    let model_style = model_text.text_style.expect("model style");
    assert_eq!((model_style.size, model_style.weight, model_style.line_height), (13.0, 500.0, 19.5), "model label uses the row's one face");
    let effort_title = awui_view::model_label::level_title(&rt.state.effort_label());
    let effort_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("effort-chip") && e.text.is_some()).expect("effort words");
    assert_eq!(effort_text.text.as_deref(), Some(effort_title.as_str()), "the effort chip shows the titled level");
    let effort_style = effort_text.text_style.expect("effort style");
    assert_eq!((effort_style.size, effort_style.weight, effort_style.line_height), (13.0, 500.0, 19.5));
    let perm_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("permission-chip") && e.text.is_some()).expect("permission words");
    let perm_style = perm_text.text_style.expect("permission style");
    assert_eq!((perm_style.size, perm_style.weight, perm_style.line_height), (13.0, 500.0, 19.5));
    let shield = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("shield") && e.path.contains("permission-chip")).expect("permission shield mark");
    assert_eq!((shield.rect[2], shield.rect[3]), (14.0, 14.0));
}

#[test]
fn chat_model_word_is_the_model_only_and_effort_shows_its_level_title() {
    let mut s = chat_state();
    s.session.as_mut().unwrap().value["config"] = serde_json::json!({
        "model": "fake/echo",
        "thinkingLevel": "low",
        "thinkingLevels": ["low", "medium", "high"],
        "models": [{ "key": "fake/echo", "provider": "fake", "id": "echo", "name": "Fake Echo", "reasoning": true }]
    });
    s.read_config();
    assert_eq!(s.model, "Fake Echo", "the chat model chip names the model alone, not its reasoning level");
    let rt = chat_runtime(s);
    let model_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("model-chip") && e.text.is_some()).expect("model words");
    assert_eq!(model_text.text.as_deref(), Some("Fake Echo"));
    let effort_text = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("effort-chip") && e.text.is_some()).expect("effort words");
    assert_eq!(effort_text.text.as_deref(), Some("Low"), "the effort chip names the reasoning level in title case");
}

#[test]
fn caution_permission_mode_wears_the_warn_wash_and_edge() {
    let mut s = chat_state();
    s.session.as_mut().unwrap().value["capabilities"]["supportsPermissionMode"] = serde_json::json!(true);
    s.session.as_mut().unwrap().value["config"]["permissionModes"] = serde_json::json!([
        { "id": "bypass", "label": "Bypass", "description": "Stops asking", "caution": true, "isDefault": true }
    ]);
    s.permission = "bypass".into();
    let rt = chat_runtime(s);
    let permission = el(&rt, "permission-chip");
    assert_eq!(permission.fill, rt.state.theme.warn.alpha(0.16), "a cautious mode takes the 16% warn wash");
    let border = permission.border_color.expect("caution border");
    assert!((border.a - 0.40).abs() < 1e-4 && border == rt.state.theme.warn.alpha(0.40), "the caution edge is 40% warn: {border:?}");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("shield") && e.path.contains("permission-chip")), "the cautious chip keeps its shield mark");

}

#[test]
fn chat_composer_empty_heights_and_offsets_match_the_web_card() {
    let mut rt = chat_runtime(chat_state());
    settle(&mut rt);
    let card = el(&rt, "composer-card");
    let input = el(&rt, "composer-input");
    let bar = el(&rt, "composer-bar");
    assert!((input.rect[3] - 30.5).abs() <= 1.0, "empty chat field is the web's one 22.5 line + 4/2 padding (30.5): {:?}", input.rect);
    assert!((card.rect[3] - 98.5).abs() <= 1.0, "settled empty chat card is 98.5 high: {:?}", card.rect);
    assert!((input.rect[0] - (card.rect[0] + 14.0)).abs() <= 0.5, "card side padding is 14: input {:?} card {:?}", input.rect, card.rect);
    assert!((input.rect[2] - (card.rect[2] - 28.0)).abs() <= 0.5, "field fills the card's 14 px insets: input {:?} card {:?}", input.rect, card.rect);
    assert!((input.rect[1] - (card.rect[1] + 12.0)).abs() <= 0.5, "card top padding is 12: input {:?} card {:?}", input.rect, card.rect);
    assert!((bar.rect[1] - (input.rect[1] + input.rect[3] + 6.0)).abs() <= 1.0, "toolbar sits 6 px under the field: bar {:?} input {:?}", bar.rect, input.rect);
    assert!((card.rect[1] + card.rect[3] - 10.0 - (bar.rect[1] + bar.rect[3])).abs() <= 0.5, "card bottom padding is 10: bar {:?} card {:?}", bar.rect, card.rect);

    // The chat field grows and wraps like the start field instead of staying a single line.
    rt.update(|s, _| s.draft = TextEdit::new("one\ntwo\nthree"));
    settle(&mut rt);
    let grown = el(&rt, "composer-input");
    assert!(grown.rect[3] > input.rect[3] + 30.0, "three lines grow the chat field: {:?} -> {:?}", input.rect, grown.rect);
    rt.update(|s, _| s.draft = TextEdit::new(&"x".repeat(500)));
    settle(&mut rt);
    let wrapped = el(&rt, "composer-input");
    let card = el(&rt, "composer-card");
    assert!(wrapped.rect[2] <= card.rect[2] && wrapped.rect[3] > input.rect[3] + 30.0 && wrapped.rect[3] <= 260.0, "long chat text wraps inside the card: wrapped {:?} card {:?}", wrapped.rect, card.rect);
}

#[test]
fn compact_density_tightens_both_composer_cards_to_the_web_padding() {
    for chat in [true, false] {
        let mut s = if chat { chat_state() } else { State::new() };
        s.appearance.density = Some(awui_client::Density::Compact);
        let rt = if chat {
            chat_runtime(s)
        } else {
            start_runtime(s)
        };
        let card = el(&rt, "composer-card");
        let input = el(&rt, "composer-input");
        assert!((input.rect[1] - (card.rect[1] + 8.0)).abs() <= 0.5, "compact top padding is 8 (chat={chat}): input {:?} card {:?}", input.rect, card.rect);
        let bar = if chat { el(&rt, "composer-bar") } else { el(&rt, "start-controls") };
        let bottom = if chat { bar.rect[1] + bar.rect[3] + 0.0 } else { el(&rt, "composer-send").rect[1] + el(&rt, "composer-send").rect[3] };
        assert!((card.rect[1] + card.rect[3] - 7.0 - bottom).abs() <= 1.0, "compact bottom padding is 7 (chat={chat}): bottom {bottom} card {:?}", card.rect);
    }
}

fn phone_start_runtime(mut s: State) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    crate::start_ui::scene(&mut s);
    let mut rt = Runtime::new(s, crate::view, (390.0, 844.0), rune::Env::new(true, 1.0));
    for _ in 0..3 { rt.frame(0.0); }
    rt
}

#[test]
fn phone_start_composer_rests_on_the_floor_with_who_answers_over_the_actions() {
    let rt = phone_start_runtime(State::new());
    assert!(rt.elements().into_iter().all(|e| e.key.as_deref() != Some("context-rail")), "a phone keeps no standing context rail");
    let card = el(&rt, "composer-card");
    let input = el(&rt, "composer-input");
    let controls = el(&rt, "start-controls");
    let send = el(&rt, "composer-send");
    assert!((card.rect[0] - 8.0).abs() <= 1.0 && (card.rect[2] - 374.0).abs() <= 1.0, "card fills the phone gutter: {:?}", card.rect);
    assert!((card.rect[1] - 673.0).abs() <= 1.0 && (card.rect[3] - 163.0).abs() <= 1.0, "card rests on the floor: {:?}", card.rect);
    assert!((844.0 - (card.rect[1] + card.rect[3]) - 8.0).abs() <= 1.0, "eight pixels of floor inset remain under the card: {:?}", card.rect);
    assert_eq!((input.rect[0], input.rect[1], input.rect[2], input.rect[3]), (20.0, 681.0, 354.0, 53.0), "the field keeps the web's phone insets");
    let attach = el(&rt, "start-attach");
    let pill = el(&rt, "start-pill");
    assert_eq!((pill.rect[0], pill.rect[2], pill.rect[3]), (20.0, 354.0, 44.0), "who answers takes a full-width 44px row");
    assert_eq!((send.rect[0], send.rect[2], send.rect[3]), (330.0, 44.0, 44.0), "Send is the phone's 44px right-hand target");
    assert!(pill.rect[1] + pill.rect[3] <= send.rect[1], "the capsule sits over the action row: {:?} {:?}", pill.rect, send.rect);
    assert!(controls.rect[0] + controls.rect[2] <= send.rect[0], "the choices stop before Send: {:?} {:?}", controls.rect, send.rect);
    assert!((attach.rect[0] - 16.0).abs() <= 1.0, "attach keeps the web's -4px gutter pull: {:?}", attach.rect);
    assert!((send.rect[1] - attach.rect[1]).abs() <= 1.0, "attach and Send share one 44px touch row: {:?} {:?}", attach.rect, send.rect);
}

#[test]
fn phone_start_title_is_one_twenty_px_line_above_the_floor_box() {
    let rt = phone_start_runtime(State::new());
    let heading = el(&rt, "start-heading");
    assert!((heading.rect[1] - 288.38).abs() <= 1.5, "title centres over the two-row card: {:?}", heading.rect);
    let line = rt.elements().into_iter().find(|e| e.role == "text" && e.path.contains("start-heading") && e.text.as_deref().is_some_and(|t| t.contains("What should"))).expect("the question line");
    let style = line.text_style.expect("question text style");
    assert_eq!((style.size, style.line_height), (20.0, 30.0), "the phone title is 20/30, not a scaled two-line 28px display");
    assert!((line.rect[3] - 30.0).abs() <= 1.0, "one line, not a wrap: {:?}", line.rect);
    let examples = el(&rt, "start-examples");
    assert!((examples.rect[1] - 364.63).abs() <= 1.5, "examples follow the same auto margin: {:?}", examples.rect);
}

#[test]
fn a_suggested_prompt_lies_in_the_empty_box_and_tab_or_its_key_takes_it() {
    let mut s = chat_state();
    s.session.as_mut().expect("a chat").value["suggestion"] = "run the tests".into();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    settle(&mut rt);
    let press = |rt: &mut Runtime<State>, key: rune::Key| { rt.key(rune::KeyEvent { key, mods: rune::Mods::default() }); };
    let drawn = |rt: &Runtime<State>| rt.elements().into_iter().any(|e| e.key.as_deref() == Some("composer-ghost") && !e.exiting);
    assert!(drawn(&rt));
    let (input, words, key) = (el(&rt, "composer-input"), el(&rt, "composer-ghost"), el(&rt, "key-tab"));
    assert_eq!(input.rect, words.rect, "the box lies over the words, so they sit where they land");
    assert!(key.rect[0] + key.rect[2] <= words.rect[0] + words.rect[2]);

    // A press on the words is a press in the box, and typing hides them.
    rt.pointer_down(words.rect[0] + 40.0, words.rect[1] + 12.0);
    rt.pointer_up(words.rect[0] + 40.0, words.rect[1] + 12.0);
    settle(&mut rt);
    assert!(rt.state.draft.focused, "the words do not swallow the press");
    press(&mut rt, rune::Key::Text("x".into()));
    settle(&mut rt);
    assert!(!drawn(&rt));
    press(&mut rt, rune::Key::Backspace);
    settle(&mut rt);
    assert!(drawn(&rt), "an emptied box offers it again");

    press(&mut rt, rune::Key::Escape);
    settle(&mut rt);
    assert!(!drawn(&rt), "Escape puts it away");
    rt.update(|s, _| s.session.as_mut().expect("a chat").value["suggestion"] = "commit this".into());
    settle(&mut rt);
    press(&mut rt, rune::Key::Tab);
    settle(&mut rt);
    assert_eq!((rt.state.draft.text.as_str(), rt.state.draft.range()), ("commit this", (11, 11)), "taken with the caret after it, not sent");
    assert!(rt.state.draft.focused && !drawn(&rt));

    rt.update(|s, _| s.draft = TextEdit::new(""));
    settle(&mut rt);
    rt.click("key-tab");
    settle(&mut rt);
    assert_eq!(rt.state.draft.text, "commit this", "the key works by mouse");

    // A long one wraps and the box grows to hold it.
    rt.update(|s, _| {
        s.draft = TextEdit::new("");
        s.session.as_mut().expect("a chat").value["suggestion"] = "check every caller of the parser ".repeat(8).into();
    });
    settle(&mut rt);
    let (input, words, card) = (el(&rt, "composer-input"), el(&rt, "composer-ghost"), el(&rt, "composer-card"));
    assert!(words.rect[3] > 50.0 && input.rect == words.rect, "{:?} {:?}", input.rect, words.rect);
    assert!(words.rect[0] + words.rect[2] <= card.rect[0] + card.rect[2] - 12.0);
}

#[test]
fn the_branch_chip_is_as_tall_as_the_pill_beside_it() {
    let rt = chat_runtime(State::new());
    let (pill, branch) = (el(&rt, "chip-group"), el(&rt, "branch-chip"));
    assert_eq!((branch.rect[1], branch.rect[3]), (pill.rect[1], pill.rect[3]), "one height and one line: branch {:?} pill {:?}", branch.rect, pill.rect);
}

/// The whole row keeps one rhythm: capsules and tools at 32 px on one line, 6 px apart.
#[test]
fn the_composer_row_is_one_height_and_one_gap() {
    let rt = chat_runtime(State::new());
    let mut row: Vec<_> = ["attach", "chip-group", "permission-chip", "branch-chip"].into_iter().filter_map(|key| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key))).collect();
    row.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
    assert!(row.len() >= 3, "the row shows its tools and capsules");
    for e in &row { assert_eq!((e.rect[1], e.rect[3]), (row[0].rect[1], 32.0), "{:?}", e.key); }
    let last = row.len() - 1;
    assert!((row[last].rect[0] - (row[last - 1].rect[0] + row[last - 1].rect[2]) - 6.0).abs() <= 0.5, "neighbours stand 6 px apart: {:?} {:?}", row[last - 1].rect, row[last].rect);
}
