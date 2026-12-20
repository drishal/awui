//! Settings → Agents' launch editor (`LaunchEditor.tsx`, `settings.css`'s `.launch-*`), opened under a harness's row by
//! its gear: the program the server runs for it, the arguments every chat child gets (one per line), and the variables
//! laid over the server's environment for it alone. A value is write-only: a stored one shows as a masked field that
//! says it is set, and a typed one is masked too. Only the machine running the server may change any of it, so where the
//! server says the launch is not editable every field is read-only and says where to make the change.
//!
//! The fields are edit buffers (`LaunchEdit`); the draft logic (changed, patch, issue) is `awui_view::launch_draft`, the
//! web's own module ported, so Save sends exactly what the browser would.

use awui_client::HarnessLaunchSettings;
use awui_view::launch_draft::{EnvRow, LaunchDraft, launch_changed, launch_draft_of, launch_issue, launch_patch_of};
use rune::{El, GrowthSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};
use serde_json::Value;

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// One variable row as typed.
#[derive(Clone, Debug, Default)]
pub struct EnvEdit {
    pub name: TextEdit,
    pub value: TextEdit,
    /// The server holds a value for this name; renaming the row lets it go.
    pub stored: bool,
    /// A launch recipe, not the server's secret: the fixed public value is safe to keep and edit.
    pub fixed: bool,
}

/// One harness's launch as typed, with the saved launch it started from.
#[derive(Clone, Debug, Default)]
pub struct LaunchEdit {
    pub saved: HarnessLaunchSettings,
    pub command: TextEdit,
    pub args: TextEdit,
    pub env: Vec<EnvEdit>,
}

impl LaunchEdit {
    pub fn of(saved: &HarnessLaunchSettings) -> Self {
        let d = launch_draft_of(saved);
        LaunchEdit {
            saved: saved.clone(),
            command: TextEdit::new(d.command),
            args: TextEdit::new(d.args),
            env: d.env.into_iter().map(|r| EnvEdit { name: TextEdit::new(r.name), value: TextEdit::new(r.value), stored: r.stored, fixed: false }).collect(),
        }
    }

    /// The draft the ported logic reads.
    pub fn draft(&self) -> LaunchDraft {
        LaunchDraft {
            command: self.command.text.clone(),
            args: self.args.text.clone(),
            env: self.env.iter().map(|r| EnvRow { name: r.name.text.clone(), value: r.value.text.clone(), stored: r.stored }).collect(),
        }
    }

    pub fn changed(&self) -> bool {
        launch_changed(&self.draft(), &self.saved)
    }

    pub fn issue(&self) -> Option<String> {
        launch_issue(&self.draft())
    }
}

/// The launches the server listed, as edit buffers in its order.
pub fn seed(launches: &[HarnessLaunchSettings]) -> Vec<LaunchEdit> {
    launches.iter().map(LaunchEdit::of).collect()
}

/// What Save adds as `harnessLaunch`: the whole entry of each launch that changed, as the web's `patchOf` sends it.
pub fn patches(edits: &[LaunchEdit]) -> Vec<Value> {
    edits.iter().filter(|e| e.changed()).map(|e| launch_patch_of(&e.saved.id, &e.draft())).collect()
}

/// The first launch that cannot be saved, with its reason.
pub fn first_issue(edits: &[LaunchEdit]) -> Option<String> {
    edits.iter().find_map(|e| e.issue())
}

/// A field of launch `li`: the buffer, or a spare one if the launch went away between the frame and the keystroke.
fn field(s: &mut State, li: usize, pick: impl Fn(&mut LaunchEdit) -> &mut TextEdit) -> &mut TextEdit {
    let st = &mut s.settings;
    let (launches, spare) = (&mut st.launches, &mut st.spare);
    match launches.get_mut(li) {
        Some(edit) => pick(edit),
        None => spare,
    }
}

/// A field of variable `i` of launch `li`, likewise.
fn env_field(s: &mut State, li: usize, i: usize, value: bool) -> &mut TextEdit {
    let st = &mut s.settings;
    let (launches, spare) = (&mut st.launches, &mut st.spare);
    match launches.get_mut(li).and_then(|l| l.env.get_mut(i)) {
        Some(row) if value => &mut row.value,
        Some(row) => &mut row.name,
        None => spare,
    }
}

/// A launch field changed: the Save bar's last answer no longer holds.
fn touched(s: &mut State) {
    s.settings.saved = false;
    s.settings.refusal = None;
    s.settings.restart_note = None;
}

fn label(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(12.5, 500.0).lh(17.0)).color(t.text_2)
}

fn hint(t: &Theme, words: String) -> El {
    text(words).font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).wrap()
}

/// The editor under harness `name`'s row: launch `li` of the dialog's list.
pub fn editor(s: &State, li: usize, name: &str, editable: bool) -> El {
    let t = &s.theme;
    let Some(edit) = s.settings.launches.get(li) else { return el() };
    let saved = &edit.saved;
    let id = saved.id.clone();
    let mut body = col()
        .key(format!("launch-{id}"))
        .w_full()
        .px(16.0)
        .pb(14.0)
        .gap(12.0)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE);

    let from_env = saved.command_from_env.clone();
    let command = TextInput::new(&edit.command)
        .label(format!("{name} command"))
        .placeholder(id.clone())
        .width(None)
        .read_only(!editable || from_env.is_some())
        .on_edit(move |s: &mut State| field(s, li, |e| &mut e.command))
        .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
        .build(&s.kit)
        .key(format!("launch-{id}-command"));
    body = body.child(col().w_full().gap(4.0).child(label(t, "Command")).child(command).child(hint(
        t,
        match &from_env {
            Some(var) => format!("{var} is set in the server's environment, and it wins over this."),
            None => format!("A path or a name on PATH; empty runs {id}. ~/ is your home folder."),
        },
    )));

    if saved.takes_args {
        let args = TextArea::new(&edit.args)
            .label(format!("{name} arguments"))
            .placeholder("One per line")
            .width(None)
            .auto_grow(2, 6)
            .read_only(!editable)
            .on_edit(move |s: &mut State| field(s, li, |e| &mut e.args))
            .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
            .build(&s.kit)
            .key(format!("launch-{id}-args"));
        body = body.child(
            col().w_full().gap(4.0).child(label(t, "Arguments")).child(args).child(hint(t, "Added to every chat's command line, one argument per line (an argument may hold spaces).".into())),
        );
    }

    if saved.takes_env {
        let mut group = col().key(format!("launch-{id}-env")).role("group").label(format!("{name} environment")).w_full().gap(6.0).growth(GrowthSpec::default()).child(label(t, "Environment"));
        for (i, row_edit) in edit.env.iter().enumerate() {
            let shown = row_edit.name.text.trim().to_string();
            let name_field = TextInput::new(&row_edit.name)
                .label(format!("Variable {} name", i + 1))
                .placeholder("NAME")
                .width(Some(200.0))
                .text_style(theme::mono_small())
                .read_only(!editable)
                .on_edit(move |s: &mut State| env_field(s, li, i, false))
                .on_change(move |s: &mut State, _tx: &mut rune::Tx| {
                    // A stored value belongs to its name: renamed, the row asks for a value of its own.
                    if let Some(r) = s.settings.launches.get_mut(li).and_then(|l| l.env.get_mut(i)) {
                        r.stored = false;
                    }
                    touched(s);
                })
                .build(&s.kit)
                .key(format!("launch-{id}-env-{i}-name"));
            let value_field = TextInput::new(&row_edit.value)
                .label(format!("Variable {} value", i + 1))
                .placeholder(if row_edit.stored { "Set (type to change)" } else { "Value" })
                .width(None)
                .secure()
                .read_only(!editable)
                .on_edit(move |s: &mut State| env_field(s, li, i, true))
                .on_change(|s: &mut State, _tx: &mut rune::Tx| touched(s))
                .build(&s.kit)
                .key(format!("launch-{id}-env-{i}-value"));
            let remove_label = if shown.is_empty() { format!("Remove variable {}", i + 1) } else { format!("Remove {shown}") };
            let mut remove = icon_button(format!("launch-{id}-env-{i}-remove"), icons::X, &remove_label, t.muted, t);
            if editable {
                remove = remove.on_press(move |s: &mut State| {
                    if let Some(l) = s.settings.launches.get_mut(li)
                        && i < l.env.len()
                    {
                        l.env.remove(i);
                    }
                    touched(s);
                });
            }
            group = group.child(
                row()
                    .key(format!("launch-{id}-env-{i}"))
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .transition(Transition::opacity())
                    .transition_motion(theme::ENTER, theme::LEAVE)
                    .child(name_field)
                    .child(el().grow(1.0).min_w(0.0).child(value_field))
                    .child(remove),
            );
        }
        let mut add = Button::new("Add a variable").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).leading(icon("plus", icons::PLUS, 12.0, t.text_2));
        if editable {
            add = add.on_press(move |s: &mut State| {
                if let Some(l) = s.settings.launches.get_mut(li) {
                    l.env.push(EnvEdit::default());
                }
                touched(s);
            });
        }
        let add = add.build(&s.kit).key(format!("launch-{id}-add")).opacity(if editable { 1.0 } else { 0.5 });
        group = group.child(row().child(add)).child(hint(
            t,
            format!("Laid over the server's environment for {name} alone, and over a project's .envrc. A value is never shown again: leave it empty to keep it."),
        ));
        body = body.child(group);
    } else {
        body = body.child(hint(t, format!("{name} starts its gateway with the server's own environment, so it takes no variables here.")));
    }

    if let Some(issue) = edit.issue() {
        body = body.child(text(issue).font(theme::small()).color(t.danger).wrap().key(format!("launch-{id}-issue")));
    }
    if !editable {
        body = body.child(hint(t, "Change these on the machine running the server: they are programs it runs.".into()));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> HarnessLaunchSettings {
        HarnessLaunchSettings { id: "claude".into(), command: String::new(), args: vec![], env_names: vec!["TOKEN".into()], takes_args: true, takes_env: true, ..Default::default() }
    }

    #[test]
    fn only_a_changed_launch_is_saved_and_a_bad_one_says_why() {
        let mut edits = seed(&[saved()]);
        assert!(patches(&edits).is_empty());
        edits[0].args = TextEdit::new("--verbose");
        assert_eq!(patches(&edits), vec![serde_json::json!({"id": "claude", "command": "", "args": ["--verbose"], "env": {"TOKEN": ""}})]);
        edits[0].env.push(EnvEdit { name: TextEdit::new("NEW"), ..Default::default() });
        assert_eq!(first_issue(&edits).as_deref(), Some("NEW needs a value."));
    }
}
