//! Settings → Agents' shared agent profiles (`SettingsDialog.tsx`'s "Shared agent profiles" card,
//! `settings.css`'s `.agent-profile*`): named seats every room and delegation can use, kept in
//! config.yml for every device. A profile names a harness (required) and optionally a model, a
//! thinking level, a permission mode and a note; an empty field is that harness's own default.
//! Provider logins stay in each harness's own auth, so no credential field exists here.
//!
//! Each profile's text lives in edit buffers (`ProfileEdit`) copied into the settings draft on every
//! keystroke, so Save, Discard and the unsaved mark stay the dialog's own. The list is replaced whole
//! and its names must be unique ignoring case; the server refuses anything else.

use serde_json::{Map, Value};
use rune::{El, GrowthSpec, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::State;
use crate::settings_ui::edit;
use crate::theme::{self, Theme};
use crate::ui::{icon_button, icons};

/// One profile's six text fields as typed.
#[derive(Clone, Debug, Default)]
pub struct ProfileEdit {
    pub name: TextEdit,
    pub harness: TextEdit,
    pub model: TextEdit,
    pub thinking: TextEdit,
    pub permission: TextEdit,
    pub note: TextEdit,
}

/// The server's profile value as text buffers: absent optional fields are empty strings.
fn text_of(value: &Value) -> String {
    value.get("name").and_then(Value::as_str).unwrap_or_default().to_string()
}

fn optional(value: &Value, key: &str) -> TextEdit {
    TextEdit::new(value.get(key).and_then(Value::as_str).unwrap_or_default())
}

impl ProfileEdit {
    fn of(value: &Value) -> Self {
        ProfileEdit {
            name: TextEdit::new(text_of(value)),
            harness: TextEdit::new(value.get("harness").and_then(Value::as_str).unwrap_or_default()),
            model: optional(value, "model"),
            thinking: optional(value, "thinking"),
            permission: optional(value, "permissionMode"),
            note: optional(value, "note"),
        }
    }

    /// The wire entry the web's `agentProfilePatchOf` sends: trimmed, with an empty optional left out.
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".into(), Value::String(self.name.text.trim().to_string()));
        map.insert("harness".into(), Value::String(self.harness.text.trim().to_string()));
        for (key, field) in [("model", &self.model), ("thinking", &self.thinking), ("permissionMode", &self.permission), ("note", &self.note)] {
            let words = field.text.trim();
            if !words.is_empty() {
                map.insert(key.into(), Value::String(words.to_string()));
            }
        }
        Value::Object(map)
    }
}

/// The buffers for the profiles the server holds.
pub fn seed(values: &[Value]) -> Vec<ProfileEdit> {
    values.iter().map(ProfileEdit::of).collect()
}

/// Copy every buffer into the draft as the whole `agentProfiles` list.
fn sync(s: &mut State) {
    let rows: Vec<Value> = s.settings.profiles.iter().map(ProfileEdit::to_value).collect();
    edit(s, move |d| d.values.agent_profiles = rows);
}

/// Why the profiles cannot be saved, in the browser's words; `None` when they can.
pub fn issue(st: &crate::settings_ui::SettingsState) -> Option<String> {
    let draft = st.draft.as_ref()?;
    if !draft.editable() || draft.values.agent_profiles.len() <= 1 {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    for value in &draft.values.agent_profiles {
        let name = value.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        if !seen.insert(name) {
            return Some("Two shared profiles share a name.".to_string());
        }
    }
    None
}

fn add(s: &mut State) {
    s.settings.profiles.push(ProfileEdit::default());
    sync(s);
}

fn remove(s: &mut State, i: usize) {
    if i < s.settings.profiles.len() {
        s.settings.profiles.remove(i);
    }
    sync(s);
}

fn hint(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(theme::small()).color(t.muted).wrap()
}

/// One profile's block: its identity over its defaults, as the web's two `.agent-profile-row`s.
fn profile_card(s: &State, i: usize, editable: bool) -> El {
    let t = &s.theme;
    let field = |edit: &TextEdit, aria: &str, placeholder: &str, key: String, get: fn(&mut State, usize) -> &mut TextEdit| {
        TextInput::new(edit)
            .label(aria.to_string())
            .placeholder(placeholder.to_string())
            .width(None)
            .read_only(!editable)
            .on_edit(move |s: &mut State| get(s, i))
            .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
            .build(&s.kit)
            .key(key)
    };
    let p = &s.settings.profiles[i];
    let name = field(&p.name, "Profile name", "e.g. reviewer", format!("profile-{i}-name"), |s, i| &mut s.settings.profiles[i].name);
    let harness = field(&p.harness, "Profile harness", "harness id (e.g. omp)", format!("profile-{i}-harness"), |s, i| &mut s.settings.profiles[i].harness);
    let model = field(&p.model, "Profile model", "provider/id (harness default)", format!("profile-{i}-model"), |s, i| &mut s.settings.profiles[i].model);
    let thinking = field(&p.thinking, "Profile thinking level", "thinking level (harness default)", format!("profile-{i}-thinking"), |s, i| &mut s.settings.profiles[i].thinking);
    let permission = field(&p.permission, "Profile permission mode", "permission mode (harness default)", format!("profile-{i}-permission"), |s, i| &mut s.settings.profiles[i].permission);
    let note = field(&p.note, "Profile note", "one line a delegating model reads", format!("profile-{i}-note"), |s, i| &mut s.settings.profiles[i].note);
    let shown = if p.name.text.trim().is_empty() { "profile".to_string() } else { p.name.text.trim().to_string() };
    let mut x = icon_button(format!("profile-{i}-remove"), icons::X, &format!("Remove {shown}"), t.muted, t);
    if editable {
        x = x.on_press(move |s: &mut State| remove(s, i));
    } else {
        x = x.opacity(0.5);
    }
    col()
        .key(format!("profile-{i}"))
        .role("listitem")
        .w_full()
        .gap(6.0)
        .px(8.0)
        .py(8.0)
        .radius(8.0)
        .border(1.0, t.hairline())
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().grow(0.9).min_w(0.0).child(name))
                .child(el().grow(1.0).min_w(0.0).child(harness))
                .child(el().grow(1.3).min_w(0.0).child(model))
                .child(x),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(el().grow(1.0).min_w(0.0).child(thinking))
                .child(el().grow(1.0).min_w(0.0).child(permission))
                .child(el().grow(1.4).min_w(0.0).child(note)),
        )
}

/// The profiles as one block under their row: a card each, then the add button.
pub fn editor(s: &State, editable: bool) -> El {
    let t = &s.theme;
    let mut list = col().key("profile-rows").role("list").label("Shared agent profiles").w_full().gap(10.0).growth(GrowthSpec::default());
    if s.settings.profiles.is_empty() {
        list = list.child(hint(t, "None yet."));
    }
    for i in 0..s.settings.profiles.len() {
        list = list.child(profile_card(s, i, editable));
    }
    let mut add_button = Button::new("Add a shared profile").variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    if editable {
        add_button = add_button.on_press(add);
    }
    let add_button = add_button.build(&s.kit).key("profile-add").opacity(if editable { 1.0 } else { 0.5 });
    col().key("profiles").w_full().gap(8.0).child(list).child(row().child(add_button))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_ui::{SettingsState, sample_draft};

    fn loaded() -> SettingsState {
        let mut st = SettingsState { draft: Some(sample_draft()), ..SettingsState::default() };
        st.reseed();
        st
    }

    #[test]
    fn profiles_seed_trim_and_round_trip_the_wire_shape() {
        let value = serde_json::json!({ "name": "reviewer", "harness": "omp", "model": "acme/mini", "thinking": "high", "permissionMode": "plan", "note": "read only" });
        let edit = ProfileEdit::of(&value);
        assert_eq!(edit.name.text, "reviewer");
        assert_eq!(edit.permission.text, "plan");
        assert_eq!(edit.to_value(), value, "an untouched profile keeps the exact wire shape");
        let sparse = ProfileEdit::of(&serde_json::json!({ "name": "writer", "harness": "claude", "model": null }));
        assert_eq!(sparse.model.text, "");
        assert_eq!(sparse.to_value(), serde_json::json!({ "name": "writer", "harness": "claude" }), "empty and null optionals are left out");
        let mut padded = edit.clone();
        padded.name = TextEdit::new("  reviewer  ");
        padded.note = TextEdit::new("   ");
        assert_eq!(padded.to_value(), serde_json::json!({ "name": "reviewer", "harness": "omp", "model": "acme/mini", "thinking": "high", "permissionMode": "plan" }));
    }

    #[test]
    fn two_profiles_with_the_same_name_block_save_ignoring_case() {
        let mut st = loaded();
        assert_eq!(st.profiles.len(), 0, "the sample has no profiles yet");
        let mut a = ProfileEdit::default();
        a.name = TextEdit::new("reviewer");
        a.harness = TextEdit::new("omp");
        st.draft.as_mut().unwrap().values.agent_profiles = vec![a.to_value()];
        assert_eq!(issue(&st), None, "one profile cannot clash");
        let mut b = a.clone();
        b.name = TextEdit::new(" Reviewer ");
        st.draft.as_mut().unwrap().values.agent_profiles.push(b.to_value());
        assert_eq!(issue(&st).as_deref(), Some("Two shared profiles share a name."));
        st.draft.as_mut().unwrap().values.agent_profiles[1] = ProfileEdit { name: TextEdit::new(""), ..b }.to_value();
        assert_eq!(issue(&st), None, "an unnamed new row is not a duplicate");
    }

    #[test]
    fn editing_one_compact_field_replaces_the_whole_list_in_the_patch() {
        let mut st = loaded();
        let mut draft = sample_draft();
        draft.values.agent_profiles = vec![serde_json::json!({ "name": "reviewer", "harness": "omp", "model": "acme/mini" })];
        // The server's answer with that list is the baseline, so an untouched list is not a change.
        let server = draft.view().server;
        draft.saved(server, None);
        st.draft = Some(draft);
        st.reseed();
        assert_eq!(st.profiles.len(), 1);
        assert!(!st.draft.as_ref().unwrap().dirty());
        st.profiles[0].model = TextEdit::new("");
        st.profiles.push(ProfileEdit::of(&serde_json::json!({ "name": "writer", "harness": "claude" })));
        sync_through(&mut st);
        let patch = st.draft.as_ref().unwrap().patch();
        assert_eq!(
            patch["agentProfiles"],
            serde_json::json!([{ "name": "reviewer", "harness": "omp" }, { "name": "writer", "harness": "claude" }]),
            "the whole list is sent, with the emptied optional omitted"
        );
        assert_eq!(issue(&st), None);
    }

    /// `sync` takes a whole `State`; this checks the draft half without building a window.
    fn sync_through(st: &mut SettingsState) {
        let rows: Vec<Value> = st.profiles.iter().map(ProfileEdit::to_value).collect();
        st.draft.as_mut().unwrap().values.agent_profiles = rows;
    }
}
