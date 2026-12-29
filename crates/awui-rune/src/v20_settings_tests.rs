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

#[test]
fn settings_agents_lists_team_bots_with_how_each_is_delegated_and_opens_the_bot_editor_over_settings() {
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    if let Some(bots) = s.team.bots.as_mut() {
        bots[1].extra.insert("route".into(), serde_json::json!("A diff needs a hostile second look."));
        bots[1].extra.insert("isolation".into(), serde_json::json!("worktree"));
        bots[1].extra.insert("followCaller".into(), serde_json::json!(true));
    }
    let mut rt = runtime(s);
    settle(&mut rt);
    assert!(visible_text(&rt, "A diff needs a hostile second look. · read-only · own worktree · caller's harness"));
    assert!(visible_text(&rt, "lead · read-only"), "an agent with no route is routed by its role");
    click_at(&mut rt, "team-agent-scout-edit");
    settle(&mut rt);
    assert!(rt.state.settings.open, "Settings stays open under the editor");
    assert!(rt.state.team.editor.open);
    assert_eq!(rt.state.team.editor.route.text, "A diff needs a hostile second look.");
    assert!(rt.state.team.editor.worktree && rt.state.team.editor.follow_caller && !rt.state.team.editor.writes);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-delegation")));
}

#[test]
fn an_agent_offered_in_some_projects_says_so_and_its_editor_ticks_them() {
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    let ws = |id: &str| awui_client::Workspace { id: id.into(), path: format!("/home/u/{id}"), name: id.into(), direnv: None };
    s.sessions.workspaces = vec![ws("awui"), ws("notes")];
    if let Some(bots) = s.team.bots.as_mut() { bots[1].extra.insert("projects".into(), serde_json::json!(["awui", "gone"])); }
    let mut rt = runtime(s);
    settle(&mut rt);
    assert!(visible_text(&rt, "research · read-only · only in awui, a closed project"));
    click_at(&mut rt, "team-agent-scout-edit");
    settle(&mut rt);
    assert_eq!(rt.state.team.editor.projects, vec!["awui".to_string(), "gone".to_string()]);
    for key in ["bot-project-notes", "bot-project-awui"] {
        rt.update(|_, tx| tx.scroll_into_view_in("bot-editor-scroll", key.to_string()));
        settle(&mut rt);
        rt.click(key);
        rt.frame(0.0);
    }
    assert_eq!(rt.state.team.editor.projects, vec!["gone".to_string(), "notes".to_string()], "a closed project's id is kept");
}

#[test]
fn the_bot_editor_lists_earlier_versions_and_a_stale_reply_adds_none() {
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    if let Some(bots) = s.team.bots.as_mut() { bots[1].extra.insert("revision".into(), serde_json::json!(4)); }
    crate::team_ui::open_editor(&mut s, Some("scout"));
    assert_eq!(s.team.editor.revision, Some(4), "a save names the version this form opened");
    let kept: Vec<awui_view::session_groups::BotRevision> = serde_json::from_value(serde_json::json!([{"revision": 3, "updatedAt": 1, "changed": ["route", "maxDepth", "maxPerTask"]}])).unwrap();
    let seq = s.team.editor.seq;
    crate::team_ui::apply_bot_reply(&mut s, crate::team_ui::BotReply::Revisions { seq: seq.wrapping_sub(1), value: kept.clone() });
    assert!(s.team.editor.revisions.is_empty(), "another bot's reply is dropped");
    crate::team_ui::apply_bot_reply(&mut s, crate::team_ui::BotReply::Revisions { seq, value: kept });
    let mut rt = runtime(s);
    settle(&mut rt);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bot-restore-3")));
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Version 3 · ") && t.ends_with(" · when to use, caps"))));
}

#[test]
fn a_lineup_opens_what_it_changes_and_a_server_without_lineups_draws_neither_list() {
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    let mut rt = runtime(s);
    settle(&mut rt);
    assert!(!visible_text(&rt, "Lineups") && !visible_text(&rt, "Recipes"));
    rt.update(|s, _| { s.team.shelf = crate::agent_shelf_ui::sample(); s.team.shelf.open = None; });
    settle(&mut rt);
    assert!(visible_text(&rt, "In use · 2 agents") && visible_text(&rt, "Differs on 2 of 2"));
    assert!(visible_text(&rt, "trace → fix → verify · asks for bug, test command"));
    // One in use has nothing to switch to.
    for key in ["lineup-everyday-switch", "lineup-deep-review-switch"] {
        rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", key.to_string()));
        settle(&mut rt);
        rt.click(key);
        settle(&mut rt);
    }
    assert_eq!(rt.state.team.shelf.open.as_deref(), Some("deep-review"));
    assert!(visible_text(&rt, "deepseek-v4.1-flash → opus-4.6 · high"));
    rt.update(|s, _| s.team.shelf.name = rune::TextEdit::new("deep  review"));
    settle(&mut rt);
    assert!(visible_text(&rt, "Replace lineup"), "the same name says it replaces");
}

#[test]
fn a_deleted_recipe_offers_undo_and_a_refused_switch_says_who_stayed() {
    use crate::agent_shelf_ui::{Reply, apply_reply};
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    s.team.shelf = crate::agent_shelf_ui::sample();
    s.team.shelf.busy = true;
    apply_reply(&mut s, Reply::Switched(Err("Switched 1 of 2. Scout: its room is running".into())));
    assert!(!s.team.shelf.busy && s.team.shelf.open.is_some(), "what is left to switch stays shown");
    assert_eq!(s.team.shelf.error.as_deref(), Some("Switched 1 of 2. Scout: its room is running"));
    // Answered as the poll does it: over its own channel, once the window runs.
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Reply::Deleted { kind: "recipes", id: "trace-and-fix".into(), name: "Trace and fix".into(), item: serde_json::json!({}), value: Ok(()) }).unwrap();
    let mut rt = runtime(s);
    rt.update(|s, _| s.team.shelf.rx = Some(rx));
    // Not `settle`: its frames add up to longer than a toast lives.
    for _ in 0..10 { rt.frame(1.0 / 60.0); }
    assert!(rt.state.toasts.undo_front_id().is_some());
    assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|key| key.starts_with("toast-action-")) && e.label.as_deref() == Some("Undo Ctrl+Z")));
}

#[test]
fn add_starters_is_offered_only_while_a_starter_name_is_free() {
    let mut s = open("agents");
    s.team = crate::team_ui::TeamState::sample();
    let names = ["Explorer", "Oracle", "Designer", "Fixer"];
    let missing_all = crate::agents_list_ui::line(&s.team.bots.as_ref().unwrap()[0], &[]);
    assert!(missing_all.contains("read-only"));
    if let Some(bots) = s.team.bots.as_mut() {
        for name in names { bots.push(awui_view::session_groups::BotProfile { id: name.to_lowercase(), name: name.into(), harness_id: Some("pi".into()), ..Default::default() }); }
    }
    let mut rt = runtime(s);
    settle(&mut rt);
    let starters = rt.elements().iter().find(|e| e.key.as_deref() == Some("team-agent-starters")).map(|e| e.opacity);
    assert_eq!(starters, Some(0.5), "every starter name is taken, so the button is dimmed and inert");
}
