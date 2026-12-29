//! V20 behavior proofs for the Settings remainder: contract data reaches its saved wire form,
//! editor-required controls exist, and invalid server settings are stopped before any HTTP write.

use rune::{Key, KeyEvent, Mods};
use super::*;

fn runtime(s: State) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

fn open(key: &str) -> State {
    let mut s = State::new();
    s.settings.open = true;
    s.settings.section = settings_ui::section_at(key);
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    s
}

fn type_at(rt: &mut rune::Runtime<State>, key: &str, words: &str) {
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", key.to_string()));
    rt.frame(0.0);
    rt.click(key);
    rt.update(|_, tx| tx.focus(format!("{key}/input"), false));
    rt.key(KeyEvent { key: Key::Command('a'), mods: Mods::default() });
    rt.key(KeyEvent { key: Key::Text(words.into()), mods: Mods::default() });
    rt.frame(0.0);
}

fn settle(rt: &mut rune::Runtime<State>) {
    for frame in 0..40 { rt.frame(frame as f64 / 60.0); }
}

fn click_at(rt: &mut rune::Runtime<State>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", key.to_string()));
    rt.frame(0.0);
    rt.click(key);
    rt.frame(0.0);
}

fn visible_text(rt: &rune::Runtime<State>, words: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some(words))
}

#[test]
fn role_edit_keeps_saved_isolation_and_advanced_execution_fields() {
    let mut s = open("agents");
    let mut previous = awui_client::DelegationRoleSettings {
        id: "reviewer".into(), route: "Review the change.".into(),
        access: Some(awui_client::RoleAccess::ReadOnly), isolation: Some(awui_client::RoleIsolation::Worktree),
        harness: Some("pi".into()), model: Some("acme/old".into()), thinking_level: Some("high".into()),
        fallback_harness: Some("omp".into()), max_per_task: Some(2), max_depth: Some(0), ..Default::default()
    };
    s.settings.draft.as_mut().unwrap().values.orchestration_roles = vec![previous.clone()];
    s.settings.reseed();
    let mut rt = runtime(s);
    click_at(&mut rt, "role-0-head");
    type_at(&mut rt, "role-0-thinking", "low");
    previous.thinking_level = Some("low".into());
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles, vec![previous], "only the edited thinking level changes; every other saved role field stays intact");
}

#[test]
fn role_removal_can_be_undone_before_saving() {
    let mut s = open("agents");
    let removed = s.settings.draft.as_ref().unwrap().values.orchestration_roles[0].clone();
    s.settings.draft.as_mut().unwrap().values.orchestration_roles.truncate(1);
    s.settings.reseed();
    let mut rt = runtime(s);
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("role-0-remove") && e.label.as_deref() == Some("Remove explorer")));
    click_at(&mut rt, "role-0-remove");
    rt.frame(0.0);
    assert!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles.is_empty());
    assert!(visible_text(&rt, "Removed explorer."), "the removal explains its inverse");
    click_at(&mut rt, "role-undo");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles, vec![removed]);
}

#[test]
fn role_form_offers_concrete_model_choice_thinking_and_per_role_validation() {
    let mut s = open("agents");
    s.settings.draft.as_mut().unwrap().values.orchestration_denied_models = vec!["pi/acme/**".into()];
    let mut rt = runtime(s);
    click_at(&mut rt, "role-0-head");
    rt.frame(0.0);
    assert!(visible_text(&rt, "Thinking level"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("role-0-model-add") || e.key.as_deref() == Some("role-0-model-pick")), "the concrete picker is present instead of model-only free text");
    type_at(&mut rt, "role-0-thinking", "low");
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles[0].thinking_level.as_deref(), Some("low"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("role-0-issue") && e.text.as_deref().is_some_and(|t| t.contains("allowed delegation models"))), "per-role policy validation is visible");
}

#[test]
fn role_caller_harness_and_unavailable_saved_target_remain_explicit_choices() {
    let mut s = open("agents");
    s.settings.draft.as_mut().unwrap().values.orchestration_roles[0].harness = None;
    s.settings.reseed();
    let mut rt = runtime(s);
    click_at(&mut rt, "role-0-head");
    rt.frame(0.0);
    assert!(visible_text(&rt, "Caller harness"));
    click_at(&mut rt, "role-0-harness-claude");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles[0].harness.as_deref(), Some("claude"));
    click_at(&mut rt, "role-0-harness-default");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().values.orchestration_roles[0].harness, None);
}

#[test]
fn network_rejects_an_out_of_range_port_before_save() {
    let mut s = open("network");
    s.settings.fields.port = rune::TextEdit::new("65536");
    settings_ui::sync(&mut s);
    let mut rt = runtime(s);
    assert_eq!(rt.state.settings.issue().as_deref(), Some("The port must be between 1 and 65535."));
    rt.click("save-button");
    assert!(!rt.state.settings.saving, "an invalid port never reaches the save route");
}

#[test]
fn tool_card_thresholds_and_timeout_are_checked_before_save() {
    let mut s = open("tools");
    s.settings.fields.min_choice = rune::TextEdit::new("0");
    s.settings.fields.timeout = rune::TextEdit::new("50");
    settings_ui::sync(&mut s);
    let mut rt = runtime(s);
    assert_eq!(rt.state.settings.issue().as_deref(), Some("Both tool-card thresholds are numbers between 0.05 and 1."));
    rt.state.settings.fields.min_choice = rune::TextEdit::new("0.7");
    settings_ui::sync(&mut rt.state);
    assert_eq!(rt.state.settings.issue().as_deref(), Some("The tool-card timeout is 100–5000 ms, or empty for the service's own default."));
    rt.click("save-button");
    assert!(!rt.state.settings.saving);
    rt.state.settings.fields.timeout = rune::TextEdit::new("");
    settings_ui::sync(&mut rt.state);
    assert_eq!(rt.state.settings.issue(), None, "empty keeps the backend's own timeout");
}

#[test]
fn last_settings_section_is_per_device_and_rejects_a_stale_name() {
    let dir = std::env::temp_dir().join(format!("awui-rune-v20-settings-{}", std::process::id()));
    let mut s = open("agents");
    s.prefs = crate::prefs::Prefs::at(dir.join("prefs.json"));
    settings_ui::choose_section(&mut s, settings_ui::section_at("acp"));
    assert_eq!(s.prefs.value("settingsSection").as_str(), Some("acp"));
    s.settings.section = settings_ui::section_at("device");
    settings_ui::restore_section(&mut s);
    assert_eq!(s.settings.section, settings_ui::section_at("acp"));
    s.prefs = crate::prefs::Prefs::at(dir.join("prefs.json"));
    s.prefs.set_value("settingsSection", "not-a-section".into());
    settings_ui::restore_section(&mut s);
    assert_eq!(s.settings.section, settings_ui::section_at("device"), "an unknown saved section never opens an empty pane");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn acp_add_supports_preset_identity_config_and_close() {
    let mut s = open("acp");
    s.settings.acp.registry = Some(settings_acp_registry());
    let mut rt = runtime(s);
    click_at(&mut rt, "acp-add");
    rt.frame(0.0);
    settle(&mut rt);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(0.0);
    assert!(!rt.state.settings.acp.add_open, "Escape closes the upper dialog before Settings");
    assert!(rt.state.settings.open, "Settings stays open under the dismissed Add dialog");
    click_at(&mut rt, "acp-add");
    rt.frame(0.0);
    settle(&mut rt);
    for n in 1..=3 {
        assert!(rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(&format!("acp-step-{n}")) && e.focusable), "the {n}th Add flow step is reachable");
    }
    for words in ["Search agents", "Enter manually", "Local ACP command"] {
        assert!(visible_text(&rt, words) || rt.elements().iter().any(|e| e.label.as_deref() == Some(words)), "missing Add flow control: {words}");
    }
    assert!(rt.elements().iter().any(|e| !e.exiting && e.label.as_deref() == Some("Google Antigravity")), "the reviewed presets are available before the registry answers");
    click_at(&mut rt, "acp-preset-antigravity");
    click_at(&mut rt, "acp-add-continue");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.acp.add.step, 2, "choosing a reviewed preset enters Identity");
    assert_eq!(rt.state.settings.acp.add.id.text, "antigravity");
    click_at(&mut rt, "acp-add-continue");
    rt.frame(0.0);
    assert_eq!(rt.state.settings.acp.add.step, 3, "a valid id reaches Config");
    let elements = rt.elements();
    let command_input = elements.iter().find(|e| e.key.as_deref() == Some("acp-new-line/input") || (e.path.ends_with("/acp-new-line/value/input") && e.role == "textbox")).expect("preset command editor");
    assert_eq!(command_input.accessible_name.as_deref(), Some("Command line"));
    let first = elements.iter().find(|e| !e.exiting && e.key.as_deref() == Some("acp-add-close")).expect("the dialog's own first close control");
    assert!(first.focused, "focus opens on the newly-mounted dialog, not Settings behind it");
    click_at(&mut rt, "acp-add-confirm");
    rt.frame(0.0);
    assert!(!rt.state.settings.acp.add_open, "adding a valid preset closes the staged form");
    let at = rt.state.settings.acp.rows.iter().position(|row| row.id.text == "antigravity").unwrap();
    click_at(&mut rt, &format!("acp-{at}-remove"));
    rt.frame(0.0);
    assert!(rt.state.settings.acp.rows.iter().all(|row| row.id.text != "antigravity"), "an unsaved added row can be removed from the draft");
}

#[test]
fn acp_saved_advanced_edits_arguments_and_variables_without_a_retyped_blob() {
    let mut s = open("acp");
    s.settings.acp.reseed(&settings_acp_agents());
    let mut rt = runtime(s);
    settle(&mut rt);
    click_at(&mut rt, "acp-0-advanced");
    settle(&mut rt);
    type_at(&mut rt, "acp-0-args", "acp\n--verbose");
    type_at(&mut rt, "acp-0-env-0-value", "write-only-example");
    let patch = acp_ui::patch(&rt.state.settings.acp).expect("an edit makes a patch");
    assert_eq!(patch[0]["args"], serde_json::json!(["acp", "--verbose"]));
    assert_eq!(patch[0]["env"]["GEMINI_API_KEY"], "write-only-example");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("acp-0-env-add")), "a variable can be added without hand-editing a text blob");
    click_at(&mut rt, "acp-0-advanced");
    settle(&mut rt);
    assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("acp-0-env-add") && e.key.as_deref() != Some("acp-0-args")), "Advanced folds its form away");
}

/// The source decides the rows, a source that is not set up cannot be turned on, and its menu picks another.
#[test]
fn the_tool_card_source_chooses_its_rows_and_what_it_still_needs() {
    let mut rt = runtime(open("tools"));
    assert!(visible_text(&rt, "Requests per hour") && !visible_text(&rt, "How sure it must be"));
    click_at(&mut rt, "normalizer-backend-trigger");
    rt.frame(0.0);
    assert!(!visible_text(&rt, "Your own decision server"), "listed only once it is set up");
    click_at(&mut rt, "normalizer-backend-option-openai-api");
    rt.frame(0.0);
    let values = |rt: &rune::Runtime<State>| rt.state.settings.draft.as_ref().unwrap().values.clone();
    assert_eq!(values(&rt).normalizer_backend, awui_client::NormalizerBackend::OpenaiApi);
    assert_eq!(awui_view::settings::normalizer_missing(&values(&rt)), Some("Set the API's address and model first."));
    click_at(&mut rt, "switch-Read other results with a model");
    assert!(!values(&rt).normalizer_enabled, "a source with no address stays off");
    rt.state.settings.fields.api_url = rune::TextEdit::new("http://127.0.0.1:11434/v1");
    rt.state.settings.fields.api_model = rune::TextEdit::new(" tiny ");
    settings_ui::sync(&mut rt.state);
    rt.frame(0.0);
    click_at(&mut rt, "switch-Read other results with a model");
    assert_eq!(rt.state.settings.issue(), None);
    assert_eq!(rt.state.settings.draft.as_ref().unwrap().patch(), serde_json::json!({"normalizerEnabled": true, "normalizerBackend": "openai-api", "normalizerApiBaseUrl": "http://127.0.0.1:11434/v1", "normalizerApiModel": "tiny"}));
}
