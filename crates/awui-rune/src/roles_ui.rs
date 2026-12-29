//! Settings → Agents' delegation roles (`RoleList.tsx`, `settings.css`'s `.role-*`): each role names a kind of work a
//! delegating agent can hand to a child (its id, a description the delegating agent reads first, extra instructions) and the
//! defaults the child gets (a harness, one concrete model, read-only or write, its own worktree or the project folder).
//!
//! A role is a card that unfurls under its header (id, description's first words, Remove); the form under them adds one.
//! The fields are edit buffers (`RoleEdit`) copied into the settings draft on every keystroke, so Save, Discard and the
//! "unsaved" mark are the dialog's own; the rules (the id's shape, a duplicate, an empty description, a model without its
//! harness) are `awui_view::role_draft`, the web's module ported, so a refusal reads the same on both.

use awui_client::{DelegationRoleSettings, RoleAccess, RoleIsolation};
use awui_view::model_policy::ModelPolicy;
use awui_view::role_draft::{RolePolicyContext, role_draft_of, role_issue_at, roles_issue};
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
    pub thinking: TextEdit,
}

impl RoleEdit {
    fn of(role: &DelegationRoleSettings) -> Self {
        RoleEdit { id: TextEdit::new(role.id.clone()), route: TextEdit::new(role.route.clone()), prompt: TextEdit::new(role.prompt.clone().unwrap_or_default()), model: TextEdit::new(role.model.clone().unwrap_or_default()), thinking: TextEdit::new(role.thinking_level.clone().unwrap_or_default()) }
    }
}

/// The buffers for the roles the server holds.
pub fn seed(roles: &[DelegationRoleSettings]) -> Vec<RoleEdit> {
    roles.iter().map(RoleEdit::of).collect()
}

/// Why the roles cannot be saved, in the words the browser uses; `None` when they can.
pub fn issue(st: &crate::settings_ui::SettingsState) -> Option<String> {
    issue_at(st, st.role_open).or_else(|| issue_at(st, None))
}

pub fn issue_at(st: &crate::settings_ui::SettingsState, at: Option<usize>) -> Option<String> {
    let draft = st.draft.as_ref()?;
    let values = &draft.values;
    let drafts: Vec<_> = values.orchestration_roles.iter().filter_map(|role| serde_json::to_value(role).ok()).map(|role| role_draft_of(&role)).collect();
    let context = RolePolicyContext {
        policy: ModelPolicy {
            allowed_models: (!values.orchestration_allowed_models.is_empty()).then(|| values.orchestration_allowed_models.clone()),
            denied_models: Some(values.orchestration_denied_models.clone()),
        },
        bounds: awui_view::role_draft::RoleBounds {
            // RoleList's web policy takes allow/deny lists here; its caps are not this model field.
            max_live_tasks: 0,
            max_tasks_per_chat: 0,
            max_depth: 1,
        },
    };
    if let Some(i) = at && let Some(role) = drafts.get(i) {
        return role_issue_at(role, &drafts, i, Some(&context));
    }
    roles_issue(&drafts, Some(&context))
}

/// `0` means the group default for the optional orchestration caps. These bounds are only a
/// parallel validation context; preserving server values remains Save's responsibility.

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
            let thinking = typed.thinking.text.trim();
            role.thinking_level = if thinking.is_empty() { None } else { Some(thinking.to_string()) };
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

    let thinking_field = TextInput::new(&typed.thinking)
        .label(format!("{shown} thinking level"))
        .placeholder("Harness default")
        .width(None)
        .text_style(theme::mono_small())
        .read_only(!editable)
        .on_edit(move |s: &mut State| &mut s.settings.roles[i].thinking)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| sync(s))
        .build(&s.kit)
        .key(format!("role-{i}-thinking"));

    // The harness line: "Default" (the child's own) and every harness this server runs.
    let current = role.harness.clone().unwrap_or_default();
    let mut harnesses = row().key(format!("role-{i}-harnesses")).role("group").label(format!("{shown} harness")).w_full().gap(6.0).flex_wrap().center_y();
    harnesses = harnesses.child(choice(format!("role-{i}-harness-default"), "Caller harness", current.is_empty(), editable, t, move |s: &mut State| set_harness(s, i, None)));
    if let Some(d) = s.settings.draft.as_ref() {
        let known = d.view().harnesses.to_vec();
        if !current.is_empty() && !known.iter().any(|h| h.id == current) {
            harnesses = harnesses.child(choice(format!("role-{i}-harness-unavailable"), &format!("{current} (unavailable)"), true, false, t, move |_| {}));
        }
        for h in known.iter() {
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
        .child(col().w_full().gap(6.0).child(label(t, "Model")).child(model_choices(s, i, role, typed)).child(row().child(choice(format!("role-{i}-model-add"), "Use the harness default", role.model.is_none(), editable, t, move |s: &mut State| clear_model(s, i)))).child(hint(t, "One concrete model of the harness above, not a pattern.")))
        .child(col().w_full().gap(4.0).child(label(t, "Thinking level")).child(thinking_field).child(hint(t, "The target harness's own level id; checked when the child starts.")))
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

fn clear_model(s: &mut State, i: usize) {
    if let Some(typed) = s.settings.roles.get_mut(i) {
        typed.model.text.clear();
    }
    edit(s, |d| {
        if let Some(role) = d.values.orchestration_roles.get_mut(i) { role.model = None; }
    });
}

fn set_harness(s: &mut State, i: usize, harness: Option<String>) {
    if let Some(typed) = s.settings.roles.get_mut(i) { typed.model = rune::TextEdit::default(); }
    edit(s, |d| {
        if let Some(role) = d.values.orchestration_roles.get_mut(i) {
            role.harness = harness;
            role.model = None;
        }
    });
}

fn undo_remove(s: &mut State) {
    let Some((at, role, typed)) = s.settings.role_removed.take() else { return };
    s.settings.roles.insert(at.min(s.settings.roles.len()), typed);
    edit(s, |d| {
        let at = at.min(d.values.orchestration_roles.len());
        d.values.orchestration_roles.insert(at, role);
    });
}

fn remove(s: &mut State, i: usize) {
    if i < s.settings.roles.len() {
        let role = s.settings.draft.as_ref().and_then(|d| d.values.orchestration_roles.get(i).cloned());
        let typed = s.settings.roles.get(i).cloned();
        s.settings.role_removed = role.zip(typed).map(|(role, typed)| (i, role, typed));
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

fn model_choices(s: &State, i: usize, role: &DelegationRoleSettings, typed: &RoleEdit) -> El {
    let Some(harness) = role.harness.clone() else { return TextInput::new(&typed.model).label("Model").width(None).build(&s.kit).key(format!("role-{i}-model")) };
    let key = format!("role-{i}-model-add");
    let button = Button::new(role.model.clone().unwrap_or_else(|| "Use the harness default".into())).variant(ButtonVariant::Outline).control_size(ControlSize::Small)
            .on_press({ let harness = harness.clone(); move |s: &mut State| {
                s.settings.role_open = Some(i);
                s.ask_role_models(harness.clone());
            } }).build(&s.kit).key(key.clone());

    let mut out = col().w_full().gap(6.0).child(button);
    if let Some(message) = issue_at(&s.settings, Some(i)) {
        out = out.child(hint(&s.theme, message.as_str()));
    }
    if s.settings.role_open != Some(i) { return out; }
    match s.settings.role_models.get(&harness) {
        Some(Ok(models)) => {
            let mut menu = crate::menus_ui::popup(&s.theme, "role-model-menu", key.as_str(), 300.0).role("menu").label("Choose a model");
            let policy = ModelPolicy { allowed_models: s.settings.draft.as_ref().and_then(|d| (!d.values.orchestration_allowed_models.is_empty()).then(|| d.values.orchestration_allowed_models.clone())), denied_models: Some(s.settings.draft.as_ref().map(|d| d.values.orchestration_denied_models.clone()).unwrap_or_default()) };
            let mut models = models.clone();
            if let Some(saved) = &role.model && !models.contains(saved) { models.push(saved.clone()); }
            let mut list = col().w_full().gap(2.0);
            for model in models {
                if !awui_view::model_policy::model_allowed(&policy, &harness, Some(model.as_str())) { continue; }
                let current = role.model.as_ref() == Some(&model);
                list = list.child(crate::menus_ui::item(&s.theme, format!("role-{i}-model-{model}"), &model, "", current, { let model = model.clone(); move |s: &mut State| {
                    if let Some(typed) = s.settings.roles.get_mut(i) { typed.model = TextEdit::new(model.clone()); }
                    sync(s);
                } }));
            }
            menu = menu.child(list.max_h(280.0).scroll(rune::ScrollSpec { stick_bottom: false }));
            out = out.child(menu);
        }
        Some(Err(error)) => out = out.child(hint(&s.theme, &format!("Models could not be read: {error}"))),
        None => out = out.child(hint(&s.theme, "Reading models from the selected harness…")),
    }
    out
}






fn add(s: &mut State) {
    let first = s.settings.draft.as_ref().and_then(|d| d.view().harnesses.iter().find(|h| h.enabled).map(|h| h.id.clone()));
    let role = DelegationRoleSettings { harness: first, access: Some(RoleAccess::ReadOnly), isolation: Some(RoleIsolation::None), ..Default::default() };
    s.settings.roles.push(RoleEdit::of(&role));
    let at = s.settings.roles.len() - 1;
    edit(s, |d| d.values.orchestration_roles.push(role));
    s.settings.role_open = Some(at);
}

/// The starters whose ids are free (`starter-roles.ts`'s `missingStarters`): adding twice never duplicates or overwrites.
fn missing_starters(s: &State) -> Vec<DelegationRoleSettings> {
    let taken = s.settings.draft.as_ref().map(|d| d.values.orchestration_roles.iter().map(|role| role.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
    awui_client::starter_roles().into_iter().filter(|role| !taken.contains(&role.id)).collect()
}

fn add_starters(s: &mut State) {
    let starters = missing_starters(s);
    s.settings.roles.extend(starters.iter().map(RoleEdit::of));
    edit(s, |d| d.values.orchestration_roles.extend(starters));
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
    let free = !missing_starters(s).is_empty();
    let mut starters = Button::new(if free { "Add starter roles" } else { "Starter roles added" }).variant(ButtonVariant::Ghost).control_size(ControlSize::Small);
    if editable && free {
        starters = starters.on_press(add_starters);
    }
    let starters = starters.build(&s.kit).key("role-starters").opacity(if editable && free { 1.0 } else { 0.5 });
    let mut block = col().key("roles").w_full().gap(8.0).child(list).child(row().gap(8.0).child(add_button).child(starters));
    if let Some((_, removed, _)) = s.settings.role_removed.clone() {
            let label = format!("Removed {}.", if removed.id.is_empty() { "new role".to_string() } else { removed.id.clone() });
            let undo = Button::new("Undo").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut State| undo_remove(s)).build(&s.kit).key("role-undo");
            block = block.child(row().w_full().gap(6.0).child(text(label).font(theme::label()).color(t.warn)).child(undo));
        }
    if let Some(words) = s.settings.role_open.and_then(|i| issue_at(&s.settings, Some(i))) {
        block = block.child(text(words).font(theme::small()).color(t.danger).wrap().key(format!("role-{}-issue", s.settings.role_open.unwrap_or(0))));
    }
    if let Some(words) = issue_at(&s.settings, None) {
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
    fn starter_roles_add_once_and_keep_the_fixers_worktree() {
        let mut s = crate::State::new();
        s.settings = loaded();
        let before = s.settings.draft.as_ref().unwrap().values.orchestration_roles.len();
        let free = missing_starters(&s).len();
        assert!((1..4).contains(&free), "the sample's explorer is never overwritten");
        add_starters(&mut s);
        let roles = &s.settings.draft.as_ref().unwrap().values.orchestration_roles;
        assert_eq!(roles.len(), before + free);
        assert_eq!(s.settings.roles.len(), roles.len());
        assert!(roles.iter().any(|role| role.id == "fixer" && role.isolation == Some(RoleIsolation::Worktree)));
        add_starters(&mut s);
        assert_eq!(s.settings.draft.as_ref().unwrap().values.orchestration_roles.len(), before + free);
        assert!(issue(&s.settings).is_none(), "{:?}", issue(&s.settings));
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
