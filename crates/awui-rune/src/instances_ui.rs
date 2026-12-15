//! Settings → Agents' instances (`InstanceList.tsx`, `settings.css`'s `.instance-*`): a built-in harness started again
//! under a name of its own, on a folder of its own (a second Claude Code account, a Codex with another home). Each row
//! is one instance: its base's monogram, its name (editable), the built-in it copies with its fixed id, and Remove. The
//! form under them adds one with the folder its sessions and sign-in live in, which becomes the first variable of its
//! launch. The list waits for a restart (each instance is an adapter built at startup), and only the machine running the
//! server may change it, like a launch.
//!
//! The rules (the id a new instance takes, its first launch, why the list cannot be saved) are
//! `awui_view::instance_draft`, the web's module ported, so Save sends exactly what the browser would.

use awui_client::{HarnessInstanceSettings, HarnessLaunchSettings};
use awui_view::instance_draft::{instance_folder_var, instance_id_for, instance_launch_draft, instances_issue};
use rune::{El, GrowthSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, TextInput};
use serde_json::Value;

use crate::State;
use crate::launch_ui::{EnvEdit, LaunchEdit};
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// The built-ins an instance may copy (`INSTANCE_BASE_IDS`): each keeps its sessions and sign-in in one folder a variable moves.
pub const BASES: &[&str] = &["pi", "omp", "claude", "codex", "grok", "dsh"];

/// The variable that moves a base's folder, as the folder field's placeholder names it.
fn folder_var(of: &str) -> &'static str {
    instance_folder_var(of).unwrap_or("Folder")
}

/// One instance as typed: the saved row (id and base are fixed once added) and its name's buffer.
#[derive(Clone, Debug, Default)]
pub struct InstanceEdit {
    pub row: HarnessInstanceSettings,
    pub name: TextEdit,
}

/// The add form under the list: the base picked (None is the first offered), the new name, and its folder.
#[derive(Clone, Debug, Default)]
pub struct AddForm {
    pub base: Option<String>,
    pub name: TextEdit,
    pub folder: TextEdit,
}

/// The instances the server listed, as edit buffers in its order.
pub fn seed(rows: &[HarnessInstanceSettings]) -> Vec<InstanceEdit> {
    rows.iter().map(|row| InstanceEdit { row: row.clone(), name: TextEdit::new(row.name.clone()) }).collect()
}

/// The rows as Save would send them: each name trimmed, as the web's `patchOf` does.
pub fn rows(edits: &[InstanceEdit]) -> Vec<HarnessInstanceSettings> {
    edits.iter().map(|e| HarnessInstanceSettings { name: e.name.text.trim().to_string(), ..e.row.clone() }).collect()
}

/// `harnessInstances` for the patch: the whole list when it differs from the saved one, else nothing.
pub fn patch(edits: &[InstanceEdit], saved: &[HarnessInstanceSettings]) -> Option<Value> {
    let now = rows(edits);
    (now != saved).then(|| serde_json::to_value(now).unwrap_or(Value::Null))
}

/// Why the list cannot be saved (an empty name, two alike), or None.
pub fn issue(edits: &[InstanceEdit]) -> Option<String> {
    // The rule reads the names as typed, untrimmed, so it sees exactly what the web's draft holds.
    let typed: Vec<HarnessInstanceSettings> = edits.iter().map(|e| HarnessInstanceSettings { name: e.name.text.clone(), ..e.row.clone() }).collect();
    instances_issue(&typed)
}

/// The bases this server offers: the built-ins it has, named as it names them.
fn bases(s: &State) -> Vec<(String, String)> {
    let Some(d) = s.settings.draft.as_ref() else { return sample_bases() };
    let view = d.view();
    BASES.iter().filter_map(|id| view.harnesses.iter().find(|h| h.id == *id).map(|h| (h.id.clone(), h.name.clone()))).collect()
}

fn sample_bases() -> Vec<(String, String)> {
    crate::settings_ui::sample_draft().view().harnesses.iter().filter(|h| folder_var(&h.id) != "Folder").map(|h| (h.id.clone(), h.name.clone())).collect()
}

/// Every id a new instance must not take: each harness's, each instance's, each ACP agent's.
fn taken(s: &State) -> Vec<String> {
    let mut ids: Vec<String> = s.settings.instances.iter().map(|e| e.row.id.clone()).collect();
    if let Some(d) = s.settings.draft.as_ref() {
        let view = d.view();
        ids.extend(view.harnesses.iter().map(|h| h.id.clone()));
        ids.extend(view.server.values.acp_agents.iter().map(|a| a.id.clone()));
    }
    ids
}

/// Add the typed instance: a row, and a launch whose one variable is its folder (typed, so the save writes it).
fn add(s: &mut State) {
    let offered = bases(s);
    let st = &s.settings;
    let base = st.add.base.clone().or_else(|| offered.first().map(|(id, _)| id.clone()));
    let (name, folder) = (st.add.name.text.trim().to_string(), st.add.folder.text.trim().to_string());
    let Some(base) = base else { return };
    if name.is_empty() || folder.is_empty() {
        return;
    }
    let id = instance_id_for(&base, &name, &taken(s));
    let st = &mut s.settings;
    st.instances.push(InstanceEdit { row: HarnessInstanceSettings { id: id.clone(), of: base.clone(), name: name.clone(), ..Default::default() }, name: TextEdit::new(name) });
    // A new instance compares its launch against nothing saved, so the folder variable is what makes it a change.
    let saved = HarnessLaunchSettings { id, takes_args: true, takes_env: true, ..Default::default() };
    let draft = instance_launch_draft(&base, &folder);
    let env = draft.env.into_iter().map(|r| EnvEdit { name: TextEdit::new(r.name), value: TextEdit::new(r.value), stored: r.stored }).collect();
    st.launches.push(LaunchEdit { saved, command: TextEdit::new(draft.command), args: TextEdit::new(draft.args), env });
    st.add.name = TextEdit::default();
    st.add.folder = TextEdit::default();
    touched(s);
}

/// Remove instance `i` and its launch: a removed instance sends no launch (it goes with the instance).
fn remove(s: &mut State, i: usize) {
    let st = &mut s.settings;
    if i >= st.instances.len() {
        return;
    }
    let gone = st.instances.remove(i).row.id;
    st.launches.retain(|l| l.saved.id != gone);
    if st.launch_open.as_deref() == Some(gone.as_str()) {
        st.launch_open = None;
    }
    touched(s);
}

fn touched(s: &mut State) {
    s.settings.saved = false;
    s.settings.refusal = None;
    s.settings.restart_note = None;
}

fn name_field(s: &mut State, i: usize) -> &mut TextEdit {
    let st = &mut s.settings;
    let (instances, spare) = (&mut st.instances, &mut st.spare);
    match instances.get_mut(i) {
        Some(e) => &mut e.name,
        None => spare,
    }
}

/// A base's monogram in a soft tile: the agent list has no logos yet, so its first letter stands in, as the web's
/// `HarnessMark` does for a harness without one.
fn mark(t: &Theme, of: &str) -> El {
    let letter = of.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
    el().w(22.0).h(22.0).radius(6.0).fill(t.hover()).center().child(text(letter).font(TextStyle::new(11.5, 600.0).lh(14.0)).color(t.text_2))
}

fn hint(t: &Theme, words: String) -> El {
    text(words).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).wrap()
}

/// The list and the add form, under the Instances row's words.
/// The web's compact harness picker (`Select`, not a segmented control): eight built-ins cannot share one
/// row on a phone. The overlay mounts on the window layer through `overlay` when the list is open.
fn base_select(s: &State, layer: &mut Vec<El>, editable: bool) -> El {
    let offered = bases(s);
    let chosen = s.settings.add.base.clone().unwrap_or_else(|| offered.first().map(|(id, _)| id.clone()).unwrap_or_default());
    let options: Vec<rune_kit::SelectOption> = offered.iter().map(|(id, name)| rune_kit::SelectOption::new(id.clone(), name.clone())).collect();
    let current = offered.iter().find(|(id, _)| *id == chosen).map(|(_, name)| name.clone()).unwrap_or_else(|| chosen.clone());
    let width = if crate::ui::NARROW.load(std::sync::atomic::Ordering::Relaxed) { crate::settings_ui::narrow_control_width() } else { 240.0 };
    rune_kit::Select::options("instance-base", &options)
        .current_label(Some(current))
        .label("Harness to copy")
        .width(width)
        .open_state(&s.settings.instance_base_select, |s: &mut State| &mut s.settings.instance_base_select)
        .on_choose(move |s: &mut State, id: &str, _| {
            if editable {
                s.settings.add.base = Some(id.to_string());
            }
        })
        .build(&s.kit, layer)
}

/// Publish the picker's listbox to the window layer while it is open (a local layer would close it).
pub fn overlay(s: &State, layer: &mut Vec<El>) {
    if !s.settings.open || s.settings.section != crate::settings_ui::section_at("agents") || bases(s).is_empty() || s.settings.draft.is_none() {
        return;
    }
    let editable = s.settings.draft.as_ref().map(|draft| {
        let view = draft.view();
        view.server.launch_editable.unwrap_or(view.editable)
    }).unwrap_or(false);
    base_select(s, layer, editable);
}

pub fn editor(s: &State, editable: bool) -> El {
    let narrow = crate::ui::NARROW.load(std::sync::atomic::Ordering::Relaxed);
    let t = &s.theme;
    let offered = bases(s);
    let name_of = |id: &str| offered.iter().find(|(b, _)| b == id).map_or_else(|| id.to_string(), |(_, n)| n.clone());
    let mut body = col().key("instances").w_full().gap(8.0);
    if s.settings.instances.is_empty() && offered.is_empty() {
        return body;
    }

    if !s.settings.instances.is_empty() {
        let mut list = col().key("instance-rows").role("list").label("Instances").w_full().gap(6.0).growth(GrowthSpec::default());
        for (i, e) in s.settings.instances.iter().enumerate() {
            let id = e.row.id.clone();
            let field = TextInput::new(&e.name)
                .label(format!("Instance {} name", i + 1))
                .width(None)
                .read_only(!editable)
                .on_edit(move |s: &mut State| name_field(s, i))
                .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
                .build(&s.kit)
                .key(format!("instance-{id}-name"));
            let shown = e.name.text.trim();
            let mut x = icon_button(format!("instance-{id}-remove"), icons::X, &format!("Remove {}", if shown.is_empty() { id.as_str() } else { shown }), t.muted, t);
            if editable {
                x = x.on_press(move |s: &mut State| remove(s, i));
            }
            let of = row()
                .gap(0.0)
                .min_w(0.0)
                .child(text(format!("{} · ", name_of(&e.row.of))).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted))
                .child(text(id.clone()).font(theme::mono_small()).color(t.muted));
            let mut line = row()
                .key(format!("instance-{id}"))
                .role("listitem")
                .w_full()
                .gap(8.0)
                .center_y()
                // Arriving rows settle in (the web's `settle-in`); a removed one leaves quickly.
                .transition(Transition::opacity())
                .transition_motion(theme::ENTER, theme::LEAVE)
                .child(mark(t, &e.row.of))
                .child(el().grow(1.0).min_w(0.0).child(field));
            // A phone hides the base/id column, as the web's `.instance-of { display: none }` does, so the
            // name field keeps its room beside the remove button.
            if !narrow {
                line = line.child(el().grow(1.0).min_w(0.0).child(of));
            }
            list = list.child(line.child(x));
        }
        body = body.child(list);
    }

    if !offered.is_empty() {
        let chosen = s.settings.add.base.clone().unwrap_or_else(|| offered[0].0.clone());
        let base_pick = base_select(s, &mut Vec::new(), editable);
        let ready = editable && !s.settings.add.name.text.trim().is_empty() && !s.settings.add.folder.text.trim().is_empty();
        let name = TextInput::new(&s.settings.add.name)
            .label("New instance name")
            .placeholder(format!("{} (work)", name_of(&chosen)))
            .width(None)
            .read_only(!editable)
            .on_edit(|s: &mut State| &mut s.settings.add.name)
            .build(&s.kit)
            .key("instance-new-name");
        let folder = TextInput::new(&s.settings.add.folder)
            .label("New instance folder")
            .placeholder(format!("{}: ~/.{chosen}-work", folder_var(&chosen)))
            .width(None)
            .text_style(theme::mono_small())
            .read_only(!editable)
            .spellcheck(false)
            .on_edit(|s: &mut State| &mut s.settings.add.folder)
            .on_submit(|s: &mut State, _tx: &mut rune::Tx| add(s))
            .build(&s.kit)
            .key("instance-new-folder");
        let mut button = Button::new("Add an instance").variant(ButtonVariant::Neutral).leading(icon("plus", icons::PLUS, 12.0, t.text_2));
        if ready {
            button = button.on_press(|s: &mut State| add(s));
        }
        let button = button.build(&s.kit).key("instance-add").opacity(if ready { 1.0 } else { 0.5 });
        let mut form = col()
            .key("instance-add-form")
            .role("group")
            .label("Add an instance")
            .w_full()
            .gap(6.0)
            .pt(4.0);
        if narrow {
            // On a phone the add form stacks: the picker, the name and the folder each get the row's width.
            form = form.child(base_pick).child(name).child(folder).child(row().child(button));
        } else {
            // The picker hugs its choices, as the web's compact select does, rather than spanning the card.
            form = form
                .child(row().child(base_pick))
                .child(row().w_full().gap(6.0).center_y().child(el().grow(1.0).min_w(0.0).child(name)).child(el().grow(1.3).min_w(0.0).child(folder)).child(button));
        }
        body = body.child(form);
    }

    if let Some(issue) = issue(&s.settings.instances) {
        body = body.child(text(issue).font(theme::small()).color(t.danger).wrap().key("instance-issue"));
    }
    if !editable {
        body = body.child(hint(t, "Change these on the machine running the server: each one is a program it runs.".into()));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_of(id: &str, of: &str, name: &str) -> HarnessInstanceSettings {
        HarnessInstanceSettings { id: id.into(), of: of.into(), name: name.into(), ..Default::default() }
    }

    #[test]
    fn the_list_is_sent_only_when_it_changed_with_names_trimmed() {
        let saved = vec![row_of("claude-work", "claude", "Work")];
        let mut edits = seed(&saved);
        assert_eq!(patch(&edits, &saved), None);
        edits[0].name = TextEdit::new("  Office ");
        assert_eq!(patch(&edits, &saved), Some(serde_json::json!([{"id": "claude-work", "of": "claude", "name": "Office"}])));
        edits[0].name = TextEdit::new("   ");
        assert_eq!(issue(&edits).as_deref(), Some("An instance needs a name."));
    }

    #[test]
    fn each_base_names_the_variable_that_moves_its_folder() {
        assert_eq!(folder_var("claude"), "CLAUDE_CONFIG_DIR");
        assert_eq!(folder_var("codex"), "CODEX_HOME");
        assert_eq!(folder_var("hermes"), "Folder");
    }
}
