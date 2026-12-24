//! Fallback Settings' runtime checks: named controls edit only the draft, order changes carry
//! their row's typed fields with them, and a remote/read-only Settings document offers no writes.

use rune::Runtime;
use crate::State;

fn runtime() -> Runtime<State> {
    let mut s = State::new();
    s.player.no_stream = true;
    s.prefs = crate::prefs::Prefs::memory();
    crate::fallback_settings_ui::scene(&mut s, false);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..5 { rt.frame(1.0 / 60.0); }
    rt
}

#[test]
fn the_rows_move_remove_and_edit_with_their_model_fields() {
    let mut rt = runtime();
    assert!(rt.find_by_role("button", "Move fallback 2 up").is_ok());
    assert!(rt.find_by_role("button", "Remove fallback 1").is_ok());
    assert!(rt.find_by_role("button", "Add fallback").is_ok());
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-down-1".to_string()));
    rt.frame(0.1);
    rt.click_by_role("button", "Move fallback 2 up");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain[0].harness, "claude");
    crate::fallback_settings_ui::sync_fields(&mut rt.state);
    assert_eq!(rt.state.settings.fallback.models[0].text, "acme/sonnet", "the typed model moved with the row");
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-remove-0".to_string()));
    rt.frame(0.1);
    rt.click_by_role("button", "Remove fallback 1");
    rt.frame(0.0);
    assert!(rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain.iter().all(|entry| entry.harness != "claude"));
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-add".to_string()));
    rt.frame(0.1);
    rt.click_by_role("button", "Add fallback");
    rt.frame(0.0);
    let count = rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain.len();
    assert_eq!(count, 3);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().patch(), serde_json::json!({"fallbacks":{"chain":[{"harness":"pi"},{"harness":"opencode","model":"provider/an-extremely-long-model-name-with-a-version-and-region"},{"harness":"omp"}],"how":"summary","on_limit":"ask","max_hops":2}}));
    let matcher = crate::settings_search::Matcher::parse("fallbacks copy").unwrap();
    assert!(matcher.keeps_row("Fallbacks", "Copy full transcript Turn off to carry over a compact briefing."));
    rt.update(|s, _| {
        let draft = s.settings.draft.as_mut().unwrap();
        draft.values.fallbacks.chain[0].model = None;
    });
    crate::fallback_settings_ui::sync_fields(&mut rt.state);
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-model-0".to_string()));
    rt.frame(0.0);
    rt.click("fallback-model-0");
    rt.update(|_, tx| tx.focus("fallback-model-0/input", false));
    rt.key(rune::KeyEvent { key: rune::Key::Command('a'), mods: rune::Mods::default() });
    rt.key(rune::KeyEvent { key: rune::Key::Text("provider/new-model".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain[0].model.as_deref(), Some("provider/new-model"));
}

#[test]
fn an_untouched_patch_stays_empty_and_a_read_only_document_disables_every_control() {
    let mut rt = runtime();
    rt.update(|s, _| {
        let sample = crate::settings_ui::sample_draft();
        let harnesses = sample.view().harness_statuses().to_vec();
        let mut document = serde_json::to_value(sample.view().server).expect("the sample serializes");
        document["values"]["fallbacks"] = serde_json::json!({"chain":[{"harness":"pi"},{"harness":"claude"}],"how":"summary","on_limit":"ask","max_hops":2});
        s.settings.draft = Some(awui_view::settings::SettingsDraft::from_value(document, &harnesses).unwrap());
        crate::fallback_settings_ui::sync_fields(s);
    });
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().patch(), serde_json::json!({}), "the section sends nothing until it changes");

    rt.update(|s, _| {
        let mut baseline = s.settings.draft.as_ref().unwrap().view().server;
        baseline.editable = false;
        baseline.writable = false;
        s.settings.draft = Some(awui_view::settings::SettingsDraft::from_responses(baseline, &[]));
    });
    for _ in 0..3 { rt.frame(0.0); }
    for label in ["Add fallback", "Move fallback 2 up", "Remove fallback 1"] {
        assert_eq!(rt.find_by_role("button", label).expect("named disabled control").focusable, false, "{label}");
    }
    assert!(!rt.state.settings.draft.as_ref().unwrap().dirty());
}

#[test]
fn model_and_thinking_values_survive_the_field_round_trip() {
    let rt = runtime();
    let state = &rt.state.settings;
    assert_eq!(state.fallback.models[1].text, "acme/sonnet");
    assert_eq!(state.fallback.thinking[1].text, "high");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("provider/an-extremely-long-model-name-with-a-version-and-region")), "the long model stays in the choices");
    let mut rt = runtime();

    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-row-1".to_string()));
    for _ in 0..8 { rt.frame(1.0 / 60.0); }
    rt.click("fallback-model-1-trigger");
    rt.frame(0.1);
    rt.click_by_role("option", "acme/opus");
    rt.frame(0.1);
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain[1].thinking, None, "choosing a different model resets thinking");
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "fallback-thinking-1".to_string()));
    rt.frame(0.1);
    rt.click("fallback-thinking-1");
    rt.update(|_, tx| tx.focus("fallback-thinking-1/input", false));
    rt.key(rune::KeyEvent { key: rune::Key::Text("max".into()), mods: rune::Mods::default() });
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.fallbacks.chain[1].thinking.as_deref(), Some("max"));
}
