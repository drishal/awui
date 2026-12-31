//! Settings → Tool cards: which model reads the results awui cannot read itself (the web's `normalizer` section in
//! SettingsDialog.tsx, the same rows and words). The chosen source decides which rows show; a search shows them all.
use awui_client::NormalizerBackend as Source;
use awui_view::settings::normalizer_missing;
use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{Select, SelectOption};

use crate::State;
use crate::fallback_settings_ui::select_menu;
use crate::settings_ui::{SettingRow, draft_switch_enabled, edit, input, phone_rows, probe_control, select_button, setting_row, stack_row, toggle_row, wide_select};

pub const NOTE: &str = "awui reads the results of common tests, builds, linters and git by itself. For any other command, a model can read the output and write its result on the row: “41 passed”, “2 errors”. The row is drawn at once and the result follows, always in the words the command printed.";

/// Each source: its name, the few words beside it in the menu, and who sees a tool's output with it.
const SOURCES: [(Source, &str, &str, &str); 7] = [
    (Source::Chat, "This chat's model", "nothing to set up", "Asks the model the chat is using, in a short hidden read-only chat. The output goes only to the provider that chat already uses."),
    (Source::Agent, "Another agent", "one model for every chat", "Asks one agent and model you pick, for every chat: a small, cheap model is enough. The output goes to that agent's provider."),
    (Source::OpenaiApi, "OpenAI-compatible API", "local or hosted", "Asks any server with a /chat/completions endpoint: your own llama.cpp, Ollama, LM Studio or vLLM, or a hosted provider. The output goes there."),
    (Source::LocalClefFlash, "Your own decision server", "decision service", "Asks the decision server at your own address. The output goes to that address only."),
    (Source::CommandCodeJev, "Command Code", "decision service", "Asks Jev through Command Code's Provider API, which passes the output to TypeSafe and has no zero-data-retention option for it."),
    (Source::Jev, "Jev", "decision service", "Asks Jev at TypeSafe, or at the proxy you set."),
    (Source::WorkersAiClefFlash, "Cloudflare Workers AI", "decision service", "Asks a decision model hosted on Cloudflare Workers AI."),
];

/// Your own decision server is listed only once it is set up (config.yml): a chat model needs no such service.
fn has_decision_server(s: &State) -> bool {
    s.settings.draft.as_ref().is_some_and(|d| d.values.normalizer_backend == Source::LocalClefFlash || !d.saved_values().normalizer_endpoint.is_empty())
}

fn source_menu(s: &State, current: &Source, editable: bool) -> Select {
    let options = SOURCES.iter().filter(|(source, ..)| *source != Source::LocalClefFlash || has_decision_server(s)).map(|(source, name, hint, _)| SelectOption::new(source.as_str(), *name).detail(*hint)).collect();
    let name = SOURCES.iter().find(|(source, ..)| source == current).map_or(current.as_str(), |(_, name, ..)| name);
    select_menu(s, "normalizer-backend", options, name, "Tool card source".into(), editable, |s: &mut State, value: &str, _: &mut Tx| {
        if let Some((source, ..)) = SOURCES.iter().find(|(source, ..)| source.as_str() == value) { edit(s, |d| d.values.normalizer_backend = source.clone()); }
        read_models(s);
    })
}

fn agent_menu(s: &State, current: &str, editable: bool) -> Select {
    // A saved agent that is gone or off stays listed, so the row says what is stored.
    let mut options: Vec<_> = s.harnesses.iter().filter(|harness| harness.capabilities.supports_read_only_open || harness.id == current)
        .map(|harness| SelectOption::new(&harness.id, &harness.display_name).disabled(!harness.available)).collect();
    if !current.is_empty() && !options.iter().any(|option| option.id() == current) { options.push(SelectOption::new(current, current).disabled(true)); }
    let name = options.iter().find(|option| option.id() == current).map_or("Pick an agent".to_string(), |option| option.label().to_string());
    select_menu(s, "normalizer-agent-harness", options, &name, "Tool card agent".into(), editable, |s: &mut State, value: &str, _: &mut Tx| {
        edit(s, |d| if d.values.normalizer_agent_harness != value { d.values.normalizer_agent_harness = value.to_string(); d.values.normalizer_agent_model.clear(); });
        read_models(s);
    })
}

fn model_menu(s: &State, harness: &str, current: &str, editable: bool) -> Select {
    let known = s.settings.role_models.get(harness).and_then(|models| models.as_ref().ok());
    let mut options = vec![SelectOption::new("", "Agent's default")];
    options.extend(known.into_iter().flatten().map(|model| SelectOption::new(model, model)));
    if !options.iter().any(|option| option.id() == current) { options.push(SelectOption::new(current, current)); }
    let name = if current.is_empty() { "Agent's default" } else { current };
    select_menu(s, "normalizer-agent-model", options, name, "Tool card model".into(), editable && !harness.is_empty(), |s: &mut State, value: &str, _: &mut Tx| {
        edit(s, |d| d.values.normalizer_agent_model = value.to_string());
    })
}

/// The chosen agent's model list, when it has not been read yet.
pub fn read_models(s: &mut State) {
    let Some(harness) = s.settings.draft.as_ref().filter(|d| d.values.normalizer_backend == Source::Agent).map(|d| d.values.normalizer_agent_harness.clone()) else { return };
    if harness.is_empty() { return; }
    s.settings.role_models_pending.push_back(harness);
    crate::settings_ui::read_pending_models(s);
}

pub fn settings_rows(s: &State) -> Vec<SettingRow> {
    let Some(draft) = s.settings.draft.as_ref() else { return Vec::new() };
    let (t, v, f) = (&s.theme, &draft.values, &s.settings.fields);
    let view = draft.view();
    let editable = view.editable && view.writable;
    let source = &v.normalizer_backend;
    let searching = crate::settings_search::Matcher::parse(&s.settings.search.text).is_some();
    let is = |sources: &[Source]| searching || sources.contains(source);
    let missing = normalizer_missing(v);
    let field = |key: &str, value: &TextEdit, label: &str, placeholder: &str, width: f32, get: fn(&mut State) -> &mut TextEdit| {
        input(value, label, placeholder, width, get).read_only(!editable).build(&s.kit).key(format!("field-{key}"))
    };
    // The keys: write-only, so a stored one only says that it is set.
    let secret = |key: &str, label: &str, value: &TextEdit, has: bool, extra: &str, get: fn(&mut State) -> &mut TextEdit| {
        let what = if label.ends_with("token") { "token" } else { "key" };
        let extra = if extra.is_empty() { String::new() } else { format!("{extra} ") };
        setting_row(t, key.into(), label,
            &format!("{}{extra}Stored in config.yml (mode 0600) and never shown again.", if has { format!("A {what} is set. Type a new one to replace it, or - to clear it. ") } else { format!("No {what} set. ") }),
            input(value, label, &if has { "Set (type to change)".to_string() } else { format!("No {what}") }, 280.0, get).secure().read_only(!editable).build(&s.kit).key(format!("field-{key}")), false)
    };
    let toggle = |key: &str, on: bool, label: &str, hint: &str, enabled: bool, set: fn(&mut awui_view::settings::SettingsDraft, bool)| {
        toggle_row(t, key.into(), label, hint, draft_switch_enabled(s, on, label, enabled, set), false)
    };
    let two = |first: El, second: El| col().items_end().gap(6.0).child(first).child(second);

    let mut rows = vec![
        toggle("normalizer-enabled", v.normalizer_enabled, "Read other results with a model",
            if v.normalizer_enabled { "On: the output of such commands goes to the source below, with home paths shortened and anything that looks like a secret removed." } else { missing.unwrap_or("Off: nothing is sent and nothing is spent.") },
            editable && (v.normalizer_enabled || missing.is_none()), |d, on| d.values.normalizer_enabled = on),
        setting_row(t, "normalizer-source".into(), "Source", SOURCES.iter().find(|(known, ..)| known == source).map_or("", |(.., egress)| egress),
            select_button(s, source_menu(s, source, editable), Some(wide_select())), false),
    ];
    if is(&[Source::Agent]) {
        rows.push(setting_row(t, "normalizer-agent".into(), "Agent and model", "Agents that can open a chat which changes nothing. Without a model, the agent's own default answers.",
            two(select_button(s, agent_menu(s, &v.normalizer_agent_harness, editable), Some(wide_select())), select_button(s, model_menu(s, &v.normalizer_agent_harness, &v.normalizer_agent_model, editable), Some(wide_select()))), false));
    }
    if is(&[Source::OpenaiApi]) {
        rows.push(setting_row(t, "normalizer-api".into(), "Address and model", "With llama.cpp, run “llama serve -hf <model>” and enter http://127.0.0.1:9931/v1. Elsewhere, it is the address before /chat/completions. Plain http only works on your own network.",
            two(field("api-url", &f.api_url, "API address", "http://127.0.0.1:9931/v1", 280.0, |s| &mut s.settings.fields.api_url), field("api-model", &f.api_model, "API model", "model id", 280.0, |s| &mut s.settings.fields.api_model)), false));
        rows.push(secret("normalizer-api-key", "API key", &f.api_key, v.has_normalizer_api_key, "Leave it empty for a local server that asks for none. A new address needs its key again.", |s| &mut s.settings.fields.api_key));
    }
    if has_decision_server(s) && is(&[Source::LocalClefFlash]) {
        rows.push(setting_row(t, "normalizer-endpoint".into(), "Server address", "The full address it answers at, path included.",
            field("endpoint", &f.endpoint, "Decision server address", "full address", 280.0, |s| &mut s.settings.fields.endpoint), false));
    }
    if is(&[Source::WorkersAiClefFlash]) {
        rows.push(setting_row(t, "normalizer-cloudflare-account".into(), "Account", "The account id Cloudflare's dashboard shows.",
            field("cf-account", &f.cf_account, "Cloudflare account id", "account id", 280.0, |s| &mut s.settings.fields.cf_account), false));
        rows.push(secret("normalizer-cloudflare-token", "Cloudflare API token", &f.cf_token, v.has_cloudflare_token, "", |s| &mut s.settings.fields.cf_token));
    }
    if is(&[Source::LocalClefFlash, Source::WorkersAiClefFlash]) {
        rows.push(setting_row(t, "normalizer-decision-model".into(), "Model", "The decision model the service should run. Empty uses clef-flash.",
            field("decision-model", &f.decision_model, "Decision model", "clef-flash", 280.0, |s| &mut s.settings.fields.decision_model), false));
    }
    if is(&[Source::Jev]) {
        rows.push(setting_row(t, "normalizer-jev-url".into(), "Address and model", "TypeSafe's own service, or a proxy for it. Pin a version such as jev-1.14.0 to hold it.",
            two(field("jev-url", &f.jev_url, "Jev endpoint", "https://api.typesafe.ai/v1/systemone", 280.0, |s| &mut s.settings.fields.jev_url), field("jev-model", &f.jev_model, "Jev model", "jev-latest", 280.0, |s| &mut s.settings.fields.jev_model)), false));
        rows.push(secret("normalizer-jev-key", "Jev API key", &f.jev_key, v.has_jev_key, "TYPESAFE_API_KEY in the server's environment wins over this one.", |s| &mut s.settings.fields.jev_key));
    }
    if is(&[Source::CommandCodeJev]) {
        rows.push(secret("normalizer-command-code-key", "Command Code API key", &f.cc_key, v.has_command_code_key, "CMD_API_KEY in the server's environment wins over this one.", |s| &mut s.settings.fields.cc_key));
    }
    if is(&[Source::Chat, Source::Agent, Source::OpenaiApi]) {
        rows.push(toggle("normalizer-live-progress", v.normalizer_live_progress, "Progress for unknown jobs", "When a background job prints lines awui cannot read, ask once how they count, then draw its progress bar without asking again.", editable, |d, on| d.values.normalizer_live_progress = on));
        rows.push(setting_row(t, "normalizer-requests".into(), "Requests per hour", "For all chats together. One request is a page of output and a one-line answer; past the limit a row keeps its ordinary look.",
            field("requests", &f.requests, "Requests per hour", "30", 90.0, |s| &mut s.settings.fields.requests), false));
    }
    if is(&[Source::LocalClefFlash, Source::CommandCodeJev, Source::Jev, Source::WorkersAiClefFlash]) {
        rows.push(setting_row(t, "normalizer-thresholds".into(), "How sure it must be", "From 0.05 to 1: that a card fits, and that it is a test run. Below either, the row keeps its ordinary look.",
            // On a phone each field takes the row (the web's `width: 100%`), so the pair wraps. Beside its words the
            // pair keeps its own width: full there took the whole row and left the words one word wide.
            if phone_rows() { row().w_full().flex_wrap() } else { row() }.gap(6.0)
                .child(field("min-choice", &f.min_choice, "Minimum probability for a card", "0.7", 90.0, |s| &mut s.settings.fields.min_choice))
                .child(field("min-noul", &f.min_noul, "Minimum probability for the test question", "0.7", 90.0, |s| &mut s.settings.fields.min_noul)), false));
        rows.push(toggle("normalizer-cache", v.normalizer_cache, "Remember answers", "The same output is not asked about twice in 7 days. Only the answer is kept, never the output.", editable, |d, on| d.values.normalizer_cache = on));
        rows.push(setting_row(t, "normalizer-timeout".into(), "Give up after", "Milliseconds, 100–5000. Empty uses 400 for your own server, 1000 for Workers AI and 2500 for Jev.",
            field("timeout", &f.timeout, "Timeout in milliseconds", "default", 90.0, |s| &mut s.settings.fields.timeout), false));
    }
    rows.push(stack_row(t, "normalizer-test".into(), "Test the saved settings", "Sends one made-up example, never your own output, and shows what came back. Save first: it uses the settings as saved.", probe_control(s), true));
    rows
}

/// Publish the section's open menus on the window's own layer; a temporary layer would drop them.
pub fn overlay(s: &State, layer: &mut Vec<El>) {
    if !s.settings.open || s.settings.section != crate::settings_ui::section_at("tools") { return; }
    let Some(draft) = s.settings.draft.as_ref() else { return };
    let (v, view) = (&draft.values, draft.view());
    let editable = view.editable && view.writable;
    source_menu(s, &v.normalizer_backend, editable).build_overlay(&s.kit, layer);
    if v.normalizer_backend == Source::Agent {
        agent_menu(s, &v.normalizer_agent_harness, editable).build_overlay(&s.kit, layer);
        model_menu(s, &v.normalizer_agent_harness, &v.normalizer_agent_model, editable).build_overlay(&s.kit, layer);
    }
}
