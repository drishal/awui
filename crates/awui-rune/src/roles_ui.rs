//! Settings → Agents' delegation roles (`RoleList.tsx`, `settings.css`'s `.role-*`): each role names a kind of work a
//! delegating agent can hand to a child (its id, a description the delegating agent reads first, extra instructions) and the
//! defaults the child gets (a harness, one concrete model, read-only or write, its own worktree or the project folder).
//!
//! A role is a card that unfurls under its header (id, description's first words, Remove); the form under them adds one.
//! The fields are edit buffers (`RoleEdit`) copied into the settings draft on every keystroke, so Save, Discard and the
//! "unsaved" mark are the dialog's own; the rules (the id's shape, a duplicate, an empty description, a model without its
//! harness) are `awui_view::role_draft`, the web's module ported, so a refusal reads the same on both.

use awui_client::{DelegationRoleSettings, RoleAccess, RoleIsolation};
use awui_view::role_draft::{role_draft_of, roles_issue};
use rune::{El, GrowthSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};

use crate::State;
use crate::settings_ui::edit;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// One role's text fields as typed. The harness, access and isolation are choices held in the draft itself.
#[derive(Clone, Debug, Default)]
pub struct RoleEdit {
    pub id: TextEdit,
    pub route: TextEdit,
    pub prompt: TextEdit,
    pub model: TextEdit,
}

impl RoleEdit {
    fn of(role: &DelegationRoleSettings) -> Self {
        RoleEdit { id: TextEdit::new(role.id.clone()), route: TextEdit::new(role.route.clone()), prompt: TextEdit::new(role.prompt.clone().unwrap_or_default()), model: TextEdit::new(role.model.clone().unwrap_or_default()) }
    }
}

/// The buffers for the roles the server holds.
pub fn seed(roles: &[DelegationRoleSettings]) -> Vec<RoleEdit> {
    roles.iter().map(RoleEdit::of).collect()
}

/// Why the roles cannot be saved, in the words the browser uses; `None` when they can.
pub fn issue(st: &crate::settings_ui::SettingsState) -> Option<String> {
    let draft = st.draft.as_ref()?;
    let drafts: Vec<_> = draft.values.orchestration_roles.iter().filter_map(|role| serde_json::to_value(role).ok()).map(|role| role_draft_of(&role)).collect();
    roles_issue(&drafts, None)
}

/// Every buffer copied into its role. A cleared instructions field stays an empty string when the role had some, so Save can clear it.
fn sync(s: &mut State) {
    let texts: Vec<RoleEdit> = s.settings.roles.clone();
    edit(s, |d| {
        for (role, typed) in d.values.orchestration_roles.iter_mut().zip(&texts) {
            role.id = typed.id.text.trim().to_string();
            role.route = typed.route.text.trim().to_string();
            let prompt = typed.prompt.text.trim();
            role.prompt = if prompt.is_empty() { role.prompt.as_ref().map(|_| String::new()) } else { Some(prompt.to_string()) };
            let model = typed.model.text.trim();
            role.model = if model.is_empty() { None } else { Some(model.to_string()) };
        }
    });
}

fn label(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(13.0, 500.0).lh(18.0)).color(t.text)
}

fn hint(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()
}

/// A pill the person picks among (the harness line): the chosen one filled, the rest quiet, all 28 high like the Launch editor's buttons.
fn choice(key: String, name: &str, on: bool, editable: bool, t: &Theme, press: impl Fn(&mut State) + 'static) -> El {
    let mut chip = row()
        .key(key)
        .h(28.0)
        .px(12.0)
        .radius(14.0)
        .center_y()
        .role("button")
        .label(name.to_string())
        .focusable(editable)
        .checked(on)
        .fill(if on { t.active() } else { t.hover() })
        .border(1.0, if on { t.hairline_strong() } else { t.hairline() })
        .motion(theme::SPRING)
        .child(text(name.to_string()).font(theme::small()).color(if on { t.text } else { t.text_2 }));
    if editable {
        chip = chip.hover(t.active()).on_press(press);
    }
    chip
}

/// A switch with its name and hint beside it, as the settings rows draw one.
fn toggle(s: &State, key: String, name: &str, words: &str, on: bool, editable: bool, set: impl Fn(&mut awui_view::settings::SettingsDraft, bool) + 'static) -> El {
    let t = &s.theme;
    let switch = if editable {
        crate::controls::switch(s, key, on, name, move |s: &mut State| {
            let next = !on;
            edit(s, |d| set(d, next));
        })
    } else {
        crate::controls::switch(s, key, on, name, |_s: &mut State| {})
    };
    row().w_full().gap(12.0).center_y().child(col().gap(2.0).grow(1.0).min_w(0.0).child(label(t, name)).child(hint(t, words))).child(switch)
}

/// One role's body: its fields, unfurled under its header.
fn body(s: &State, i: usize, editable: bool) -> El {
    let t = &s.theme;
    let Some(role) = s.settings.draft.as_ref().and_then(|d| d.values.orchestration_roles.get(i)) else { return el() };
    let Some(typed) = s.settings.roles.get(i) else { return el() };
    let shown = if role.id.is_empty() { format!("Role {}", i + 1) } else { role.id.clone() };
    let id_field = TextInput::new(&typed.id)
        .label(format!("{shown} name"))
        .placeholder("explorer")
        .width(None)
        .text_style(theme::mono_small())
        .read_only(!editable)
        .on_edit(move |s: &mut State| &mut s.settings.roles[i].id)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(format!("role-{i}-id"));
    let route_field = TextArea::new(&typed.route)
        .label(format!("{shown} description"))
        .placeholder("What this role is for")
        .width(None)
        .auto_grow(2, 5)
        .read_only(!editable)
        .on_edit(move |s: &mut State| &mut s.settings.roles[i].route)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(format!("role-{i}-route"));
    let prompt_field = TextArea::new(&typed.prompt)
        .label(format!("{shown} instructions"))
        .placeholder("Optional")
        .width(None)
        .auto_grow(2, 6)
        .read_only(!editable)
        .on_edit(move |s: &mut State| &mut s.settings.roles[i].prompt)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(format!("role-{i}-prompt"));
    let model_field = TextInput::new(&typed.model)
        .label(format!("{shown} model"))
        .placeholder("provider/model, or empty for the harness default")
        .width(None)
        .text_style(theme::mono_small())
        .read_only(!editable)
        .on_edit(move |s: &mut State| &mut s.settings.roles[i].model)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(format!("role-{i}-model"));

    // The harness line: "Default" (the child's own) and every harness this server runs.
    let current = role.harness.clone().unwrap_or_default();
    let mut harnesses = row().key(format!("role-{i}-harnesses")).role("group").label(format!("{shown} harness")).w_full().gap(6.0).flex_wrap().center_y();
    harnesses = harnesses.child(choice(format!("role-{i}-harness-default"), "Default", current.is_empty(), editable, t, move |s: &mut State| set_harness(s, i, None)));
    if let Some(d) = s.settings.draft.as_ref() {
        for h in d.view().harnesses.iter().filter(|h| h.enabled) {
            let id = h.id.clone();
            harnesses = harnesses.child(choice(format!("role-{i}-harness-{}", h.id), &h.name, current == h.id, editable, t, move |s: &mut State| set_harness(s, i, Some(id.clone()))));
        }
    }

    let read_only = role.access.as_ref().is_none_or(|a| *a != RoleAccess::Write);
    let worktree = role.isolation.as_ref().is_some_and(|x| *x == RoleIsolation::Worktree);
    col()
        .key(format!("role-{i}-body"))
        .w_full()
        .px(12.0)
        .pb(12.0)
        .gap(12.0)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(col().w_full().gap(4.0).child(label(t, "Name")).child(id_field).child(hint(t, "Lowercase letters, digits and dashes. A delegating agent passes it as the role.")))
        .child(col().w_full().gap(4.0).child(label(t, "Description")).child(route_field).child(hint(t, "What this role is for: the sentence a delegating agent reads first.")))
        .child(col().w_full().gap(4.0).child(label(t, "Instructions")).child(prompt_field).child(hint(t, "Extra instructions for the child. Empty uses only the role's access and your brief.")))
        .child(col().w_full().gap(6.0).child(label(t, "Harness")).child(harnesses).child(hint(t, "The child runs in this harness; its own defaults fill what is left blank.")))
        .child(col().w_full().gap(4.0).child(label(t, "Model")).child(model_field).child(hint(t, "One concrete model of the harness above, not a pattern.")))
        .child(toggle(s, format!("role-{i}-readonly"), "Read only", "The child may read and report; it cannot change files.", read_only, editable, move |d, on| {
            if let Some(role) = d.values.orchestration_roles.get_mut(i) {
                role.access = Some(if on { RoleAccess::ReadOnly } else { RoleAccess::Write });
            }
        }))
        .child(toggle(s, format!("role-{i}-worktree"), "Own worktree", "Run the child in an isolated checkout instead of the project folder.", worktree, editable, move |d, on| {
            if let Some(role) = d.values.orchestration_roles.get_mut(i) {
                role.isolation = Some(if on { RoleIsolation::Worktree } else { RoleIsolation::None });
            }
        }))
}

fn set_harness(s: &mut State, i: usize, harness: Option<String>) {
    edit(s, |d| {
        if let Some(role) = d.values.orchestration_roles.get_mut(i) {
            role.harness = harness;
        }
    });
}

fn remove(s: &mut State, i: usize) {
    if i < s.settings.roles.len() {
        s.settings.roles.remove(i);
    }
    s.settings.role_open = match s.settings.role_open {
        Some(open) if open == i => None,
        Some(open) if open > i => Some(open - 1),
        other => other,
    };
    edit(s, |d| {
        if i < d.values.orchestration_roles.len() {
            d.values.orchestration_roles.remove(i);
        }
    });
}

fn add(s: &mut State) {
    let first = s.settings.draft.as_ref().and_then(|d| d.view().harnesses.iter().find(|h| h.enabled).map(|h| h.id.clone()));
    let role = DelegationRoleSettings { harness: first, access: Some(RoleAccess::ReadOnly), isolation: Some(RoleIsolation::None), ..Default::default() };
    s.settings.roles.push(RoleEdit::of(&role));
    let at = s.settings.roles.len() - 1;
    edit(s, |d| d.values.orchestration_roles.push(role));
    s.settings.role_open = Some(at);
}

/// The roles as one block under its row: a card per role, then the add button and the first reason Save must wait.
pub fn editor(s: &State, editable: bool) -> El {
    let t = &s.theme;
    let mut list = col().key("role-rows").role("list").label("Delegation roles").w_full().gap(8.0).growth(GrowthSpec::default());
    let roles = s.settings.draft.as_ref().map(|d| d.values.orchestration_roles.clone()).unwrap_or_default();
    if roles.is_empty() {
        list = list.child(hint(t, "No roles yet. A role names a kind of work, such as a read-only explorer, with the defaults its child gets."));
    }
    for (i, role) in roles.iter().enumerate() {
        let open = s.settings.role_open == Some(i);
        let name = if role.id.is_empty() { "New role".to_string() } else { role.id.clone() };
        let first_words = role.route.lines().next().unwrap_or("").to_string();
        let mut remove_button = icon_button(format!("role-{i}-remove"), icons::X, &format!("Remove {name}"), t.muted, t);
        if editable {
            remove_button = remove_button.on_press(move |s: &mut State| remove(s, i));
        }
        let header = row()
            .key(format!("role-{i}-head"))
            .w_full()
            .min_h(44.0)
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .role("button")
            .label(format!("{name} role"))
            .focusable(true)
            .expanded(open)
            .on_press(move |s: &mut State| s.settings.role_open = if s.settings.role_open == Some(i) { None } else { Some(i) })
            .child(icon(format!("role-{i}-chevron"), if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 14.0, t.muted).motion(theme::SPRING))
            .child(text(name).font(theme::mono_small()).color(t.text))
            .child(el().grow(1.0).min_w(0.0).child(text(first_words).font(theme::small()).color(t.muted).truncate()))
            .child(remove_button);
        let mut card = col()
            .key(format!("role-{i}"))
            .role("listitem")
            .w_full()
            .radius(12.0)
            .fill(t.hover())
            .border(1.0, t.hairline())
            .growth(GrowthSpec::default())
            .transition(Transition::opacity())
            .transition_motion(theme::ENTER, theme::LEAVE)
            .child(header);
        if open {
            card = card.child(body(s, i, editable));
        }
        list = list.child(card);
    }
    let mut add_button = Button::new("Add a role").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).leading(icon("role-add-plus", icons::PLUS, 12.0, t.text_2));
    if editable {
        add_button = add_button.on_press(add);
    }
    let add_button = add_button.build(&s.kit).key("role-add").opacity(if editable { 1.0 } else { 0.5 });
    let mut block = col().key("roles").w_full().gap(8.0).child(list).child(row().child(add_button));
    if let Some(words) = issue(&s.settings) {
        block = block.child(text(words).font(theme::small()).color(t.danger).wrap().key("role-issue"));
    }
    block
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
    fn the_sample_roles_seed_one_buffer_each_and_are_savable() {
        let st = loaded();
        assert_eq!(st.roles.len(), 2);
        assert_eq!(st.roles[0].id.text, "explorer");
        assert_eq!(st.roles[0].model.text, "acme/mini");
        assert_eq!(issue(&st), None);
        // Untouched roles are not a change to save.
        assert!(!st.draft.as_ref().unwrap().dirty());
    }

    #[test]
    fn a_bad_name_an_empty_description_and_a_duplicate_each_say_why() {
        let mut st = loaded();
        st.draft.as_mut().unwrap().values.orchestration_roles[1].id = "Bad Name".into();
        assert!(issue(&st).unwrap().contains("lowercase letter"));
        st.draft.as_mut().unwrap().values.orchestration_roles[1].id = "explorer".into();
        assert!(issue(&st).unwrap().contains("already defined"));
        st.draft.as_mut().unwrap().values.orchestration_roles[1].id = "implementer".into();
        st.draft.as_mut().unwrap().values.orchestration_roles[1].route = String::new();
        assert!(issue(&st).unwrap().contains("description"));
    }
}
