//! Settings → Awui harness (`SettingsDialog.tsx`'s Awui panel): the providers the read-only Awui chat can
//! call, kept in the harness's own agent folder (`GET`/`PUT /api/awui/settings`), and the opt-in that shares
//! the user's terminal Pi login. A provider's API key is write-only: the server says only whether one is
//! stored (`hasApiKey`), the field starts blank, a blank keeps the stored key, and `-` clears it. Nothing in
//! this module reads the agent folder, a credential, or the user's Pi config; it only sends what the dialog
//! holds through `awui-client` and draws what the server answered.
//!
//! A provider row is an edit buffer; the request body is the web's `saveAwui` shape exactly: providers by
//! name with only a typed key (or the clear sentinel), and `shareAuth` only when the toggle changed.

use awui_client::AwuiSettingsSnapshot;
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};
use serde_json::{Map, Value, json};

use crate::settings_ui;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

const ROW_H: f32 = 64.0;

/// One provider row as typed: its name, endpoint, API kind and write-only key.
#[derive(Clone, Debug, Default)]
pub struct ProviderEdit {
    pub name: rune::TextEdit,
    pub base_url: rune::TextEdit,
    pub api: rune::TextEdit,
    pub api_key: rune::TextEdit,
    /// The server holds a key for this provider; the field stays blank and says so.
    pub had_key: bool,
    pub model_overrides: Option<Value>,
}

/// What the section keeps: the last snapshot, the rows being edited, the share toggle as loaded and as now.
#[derive(Clone, Debug, Default)]
pub struct AwuiState {
    pub snapshot: Option<AwuiSettingsSnapshot>,
    pub rows: Vec<ProviderEdit>,
    pub share_auth: bool,
    pub loaded_share: bool,
    pub pi_login: bool,
    pub busy: bool,
    pub saved: bool,
    pub error: Option<String>,
}

/// One worker answer: the snapshot from a read or a save, or why it failed.
pub enum Reply {
    Loaded(Result<AwuiSettingsSnapshot, String>),
    Saved(Result<AwuiSettingsSnapshot, String>),
}

impl AwuiState {
    /// Adopt a server snapshot as the new baseline: rows rebuilt, typed keys forgotten, share as stored.
    pub fn adopt(&mut self, snapshot: AwuiSettingsSnapshot) {
        self.rows = snapshot
            .providers
            .iter()
            .map(|(name, provider)| ProviderEdit {
                name: rune::TextEdit::new(name.clone()),
                base_url: rune::TextEdit::new(provider.base_url.clone()),
                api: rune::TextEdit::new(provider.api.clone()),
                api_key: rune::TextEdit::default(),
                had_key: provider.has_api_key,
                model_overrides: provider.model_overrides.clone(),
            })
            .collect();
        self.share_auth = snapshot.share_auth;
        self.loaded_share = snapshot.share_auth;
        self.pi_login = snapshot.pi_login;
        self.snapshot = Some(snapshot);
        self.error = None;
        self.saved = false;
    }

    /// The `PUT /api/awui/settings` body the web sends: named, non-empty rows only; a blank key is
    /// omitted (keeps the stored one), `-` clears it, and `shareAuth` rides only when it changed.
    pub fn request_body(&self) -> Value {
        let mut providers = Map::new();
        for row in &self.rows {
            let name = row.name.text.trim();
            let base_url = row.base_url.text.trim();
            if name.is_empty() || base_url.is_empty() {
                continue;
            }
            let mut provider = Map::new();
            provider.insert("baseUrl".into(), json!(base_url));
            let api = row.api.text.trim();
            provider.insert("api".into(), json!(if api.is_empty() { "openai-completions" } else { api }));
            if !row.api_key.text.is_empty() {
                let key = if row.api_key.text == "-" { "" } else { row.api_key.text.as_str() };
                provider.insert("apiKey".into(), json!(key));
            }
            if let Some(overrides) = &row.model_overrides {
                provider.insert("modelOverrides".into(), overrides.clone());
            }
            providers.insert(name.to_string(), Value::Object(provider));
        }
        let mut body = Map::new();
        body.insert("providers".into(), Value::Object(providers));
        if self.share_auth != self.loaded_share {
            body.insert("shareAuth".into(), json!(self.share_auth));
        }
        Value::Object(body)
    }

    /// Add a blank provider row (`.awui-provider`), keeping the default API kind the web fills.
    pub fn add_provider(&mut self) {
        self.rows.push(ProviderEdit { api: rune::TextEdit::new("openai-completions"), ..Default::default() });
        self.saved = false;
        self.error = None;
    }

    /// The still scene's clearly offline data: only a scene installs this, never the live window.

    pub fn sample() -> Self {
        let snapshot: AwuiSettingsSnapshot = serde_json::from_value(json!({
            "providers": {
                "litellm": {"baseUrl": "http://127.0.0.1:4000/v1", "api": "openai-completions", "hasApiKey": true},
                "local": {"baseUrl": "http://127.0.0.1:8080/v1", "api": "openai-completions", "hasApiKey": false}
            },
            "shareAuth": false,
            "piLogin": true
        }))
        .expect("explicit provider sample");
        let mut state = AwuiState::default();
        state.adopt(snapshot);
        state
    }
}

fn touched(s: &mut State) {
    s.settings.awui.saved = false;
    s.settings.awui.error = None;
}

fn note(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(theme::small()).color(t.muted).wrap()
}


fn field(s: &mut State, i: usize, pick: impl Fn(&mut ProviderEdit) -> &mut rune::TextEdit) -> &mut rune::TextEdit {
    let st = &mut s.settings;
    match st.awui.rows.get_mut(i) {
        Some(edit) => pick(edit),
        None => &mut st.spare,
    }
}

/// One provider's editable fields: its name and remove control, its endpoint, and its API kind and key.
fn provider_row(s: &State, i: usize, edit: &ProviderEdit) -> El {
    let t = &s.theme;
    let shown = edit.name.text.trim().to_string();
    let name = TextInput::new(&edit.name)
        .label(format!("Provider {} name", i + 1))
        .placeholder("name (e.g. litellm)")
        .width(None)
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.name))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("awui-provider-{i}-name"));
    let base_url = TextInput::new(&edit.base_url)
        .label(format!("Base URL for {}", if shown.is_empty() { "provider" } else { shown.as_str() }))
        .placeholder("http://host:8085/v1")
        .width(None)
        .text_style(theme::mono_small())
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.base_url))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("awui-provider-{i}-base-url"));
    let api = TextInput::new(&edit.api)
        .label(format!("API kind for {}", if shown.is_empty() { "provider" } else { shown.as_str() }))
        .placeholder("openai-completions")
        .width(None)
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.api))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("awui-provider-{i}-api"));
    let key = TextInput::new(&edit.api_key)
        .label(format!("API key for {}", if shown.is_empty() { "provider" } else { shown.as_str() }))
        .placeholder(if edit.had_key { "Set (type to change)" } else { "No key" })
        .width(None)
        .secure()
        .on_edit(move |s: &mut State| field(s, i, |e| &mut e.api_key))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("awui-provider-{i}-key"));
    let remove_label = if shown.is_empty() { format!("Remove provider {}", i + 1) } else { format!("Remove {shown}") };
    let remove = crate::ui::icon_button(format!("awui-provider-{i}-remove"), icons::X, &remove_label, t.muted, t).on_press(move |s: &mut State| {
        if i < s.settings.awui.rows.len() {
            s.settings.awui.rows.remove(i);
        }
        touched(s);
    });
    let mut block = col().key(format!("awui-provider-{i}")).w_full().gap(6.0);
    block = block.child(row().w_full().gap(6.0).center_y().child(el().grow(1.0).min_w(0.0).child(name)).child(remove));
    block = block.child(base_url);
    block = block
        .child(row().w_full().gap(6.0).child(el().grow(1.0).min_w(0.0).child(api)).child(el().grow(1.0).min_w(0.0).child(key)))
        .child(if edit.had_key { note(t, "A key is stored. Leave it blank to keep it, or type - to clear it.") } else { el() });
    block
}

/// The "Share Pi's login" row: the switch, disabled when there is no Pi login to share or a save is out.
fn share_row(s: &State) -> El {
    let t = &s.theme;
    let awui = &s.settings.awui;
    let live = awui.pi_login && !awui.busy;
    let switch = crate::controls::switch_enabled(s, "awui-share-auth".into(), awui.share_auth, "Share Pi's login", live, |s: &mut State| {
        s.settings.awui.share_auth = !s.settings.awui.share_auth;
        touched(s);
    });
    let words = if awui.pi_login {
        "Use what your terminal pi is logged into. Pi's providers are copied in when you turn it on; ones you set here stay as they are."
    } else {
        "No pi login found (~/.pi/agent/auth.json): log into pi first to share it."
    };
    let line = row().w_full().min_h(ROW_H).px(16.0).py(10.0).gap(16.0).center_y().child(settings_ui::row_text(t, "Share Pi's login", words).grow(1.0).min_w(0.0)).child(switch);
    settings_ui::ruled(t, "awui-share".into(), line, false)
}

/// The providers row's body: each provider, the add button, and the empty state the web words.
fn providers_row(s: &State) -> El {
    let t = &s.theme;
    let awui = &s.settings.awui;
    let mut body = col().w_full().px(16.0).py(12.0).gap(10.0).child(settings_ui::row_text(t, "Providers", "Leave a key blank to keep the stored one; type - to clear it.").w_full());
    if awui.rows.is_empty() {
        let words = if awui.share_auth { "None yet." } else { "None yet: add one, or share Pi's login above." };
        body = body.child(text(words.to_string()).font(theme::small()).color(t.muted));
    } else {
        let mut list = col().key("awui-providers").role("group").label("Providers").w_full().gap(12.0);
        for (i, edit) in awui.rows.iter().enumerate() {
            if i > 0 {
                list = list.child(el().w_full().h(1.0).fill(t.hairline()));
            }
            list = list.child(provider_row(s, i, edit));
        }
        body = body.child(list);
    }
    let mut add = Button::new("Add provider").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).leading(icon("plus", icons::PLUS, 12.0, t.text_2));
    if !awui.busy {
        add = add.on_press(|s: &mut State| s.settings.awui.add_provider());
    }
    body = body.child(row().child(add.build(&s.kit).key("awui-add-provider")));
    settings_ui::ruled(t, "awui-providers-row".into(), body, true)
}

/// The whole section: its name, note, share toggle, providers and any error in the server's words.
pub(crate) fn section(s: &State) -> El {
    let t = &s.theme;
    let awui = &s.settings.awui;
    let mut body = col()
        .key("settings-awui")
        .w_full()
        .max_w(880.0)
        .gap(14.0)
        .child(text("Awui harness".to_string()).font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text))
        .child(note(t, "The providers the read-only Awui chat can call, kept in its own agent folder."));
    if awui.snapshot.is_some() {
        body = body.child(settings_ui::card(t, vec![share_row(s), providers_row(s)]));
    } else if awui.busy {
        body = body.child(note(t, "Reading the Awui harness's provider settings…"));
    } else {
        body = body.child(note(t, "The Awui harness's provider settings are read when this section opens."));
    }
    if let Some(error) = &awui.error {
        body = body.child(
            row()
                .key("awui-error")
                .w_full()
                .gap(6.0)
                .child(icon("bad", icons::WARNING, 13.0, t.danger))
                .child(text(error.clone()).font(theme::small()).color(t.danger).wrap().grow(1.0).min_w(0.0)),
        );
    }
    if awui.saved {
        body = body.child(text("Saved.".to_string()).font(theme::small()).color(t.ok).key("awui-saved"));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_provider(key: &str, had_key: bool) -> AwuiState {
        AwuiState {
            rows: vec![ProviderEdit {
                name: rune::TextEdit::new("litellm"),
                base_url: rune::TextEdit::new(" http://127.0.0.1:4000/v1 "),
                api: rune::TextEdit::new("openai-completions"),
                api_key: rune::TextEdit::new(key),
                had_key,
                model_overrides: None,
            }],
            loaded_share: false,
            ..Default::default()
        }
    }

    #[test]
    fn a_blank_key_is_omitted_a_typed_key_is_sent_and_a_dash_clears_the_stored_one() {
        let blank = with_provider("", true).request_body();
        assert!(blank["providers"]["litellm"].get("apiKey").is_none(), "blank keeps the stored key");
        assert_eq!(blank["providers"]["litellm"]["baseUrl"], "http://127.0.0.1:4000/v1");
        let typed = with_provider("sk-new", false).request_body();
        assert_eq!(typed["providers"]["litellm"]["apiKey"], "sk-new");
        let cleared = with_provider("-", true).request_body();
        assert_eq!(cleared["providers"]["litellm"]["apiKey"], "");
        assert!(blank.get("shareAuth").is_none(), "an unchanged toggle is not sent");
    }

    #[test]
    fn share_auth_rides_only_when_it_changed_and_blank_names_or_urls_are_dropped() {
        let mut state = with_provider("", false);
        state.share_auth = true;
        assert_eq!(state.request_body()["shareAuth"], json!(true));
        state.rows.push(ProviderEdit { name: rune::TextEdit::new("  "), base_url: rune::TextEdit::new("http://x/v1"), ..Default::default() });
        state.rows.push(ProviderEdit { name: rune::TextEdit::new("noname"), base_url: rune::TextEdit::new("  "), ..Default::default() });
        let body = state.request_body();
        assert_eq!(body["providers"].as_object().unwrap().len(), 1);
        assert!(body["providers"]["litellm"]["apiKey"].is_null());
    }

    #[test]
    fn an_empty_api_kind_takes_the_web_default() {
        let mut state = with_provider("", false);
        state.rows[0].api = rune::TextEdit::new("  ");
        assert_eq!(state.request_body()["providers"]["litellm"]["api"], "openai-completions");
    }
}
