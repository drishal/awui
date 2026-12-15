//! Settings → Agents' harness list (`AgentList.tsx`, `settings.css`'s `.agent-*`): each harness in the
//! dialog's order with its mark, name, status and switch, a grip's ↑/↓ to move it one place, Check again
//! (the server's own probe, its answer applied to the row), and the gear that unfurls its launch. The
//! first harness that is on and available is where awui starts, and its row says "Default". The check
//! interval below the list and "Use the default order" are the same draft as the rest of the form: Save
//! sends `harnessOrder`, `harnessesOff` and `harnessCheckMinutes` together. A harness that is off is
//! never started or probed; the last one on cannot be turned off, because a new page needs one to start in.
//!
//! The order and the refusal rules are `awui_view::settings::SettingsDraft`, the web's own logic ported;
//! this module owns only the rows and their controls.

use awui_client::HarnessStatus;
use awui_view::settings::{HarnessView, SettingsView};
use rune::{El, TextStyle, col, el, row, text, SurfaceFit};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::settings_ui;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// The row's own height (`settings_ui`'s rows are 64 px; this module draws inside that shape).
const ROW_H: f32 = 64.0;
const MARK: f32 = 22.0;

fn view(s: &State) -> SettingsView {
    match &s.settings.draft {
        Some(draft) => draft.view(),
        None => settings_ui::sample_draft().view(),
    }
}

/// The harness awui starts in: the first one that is on and available, in the order the list shows.
pub(crate) fn start_harness(rows: &[HarnessView]) -> Option<String> {
    rows.iter().find(|row| row.enabled && row.available).map(|row| row.id.clone())
}

/// The harness's own mark, or the first letter of its name in the same tile when it has none.
fn mark(t: &Theme, harness: &HarnessView) -> El {
    let tile = el().key("mark").size(MARK, MARK).radius(6.0).center().fill(t.hover());
    match crate::harness_mark::mark(&harness.id) {
        Some(pixels) => tile.child(el().key("mark-pixels").size(14.0, 14.0).pixels_fit(&pixels, SurfaceFit::Fit).pixels_tint(t.text_2)),
        None => {
            let letter = harness.name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
            tile.child(text(letter).font(TextStyle::new(11.5, 600.0).lh(14.0)).color(t.text_2))
        }
    }
}

/// A small arrow button that moves the row one place; disabled at the list's ends and when the list is
/// read-only. The web's grip takes ↑/↓ with the arrow keys; Rune's affordance is the same two moves as
/// visible buttons, each with its own name.
fn move_button(t: &Theme, key: String, glyph: crate::icons::Glyph, ink: rune::Color, label: String, live: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let mut button = el()
        .key(key.clone())
        .role("button")
        .label(label)
        .focusable(live)
        .size(22.0, 20.0)
        .radius(5.0)
        .center()
        .hover(if live { t.hover() } else { t.hover().alpha(0.0) });
    if live {
        button = button.on_press(on_press);
    } else {
        button = button.opacity(0.35);
    }
    let glyph = icon("arrow", glyph, 12.0, ink);
    crate::ripple::on(button.child(glyph), &key, 5.0, t.text, 0.12)
}

/// The "Default" chip beside the start harness's name (`.agent-default`).
fn default_chip(t: &Theme, id: &str) -> El {
    el()
        .key(format!("agent-{id}-default"))
        .h(18.0)
        .px(6.0)
        .radius(5.0)
        .fill(t.hover())
        .center()
        .child(text("Default").font(TextStyle::new(11.0, 600.0).lh(14.0)).color(t.text_2))
}

fn hint(t: &Theme, words: String) -> El {
    text(words).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()
}

/// One harness row: the moves, its mark and words, Check again, the launch gear, and the switch. The gear
/// and the launch editor are `launch_ui`'s; this row only decides where they sit, exactly as the web's.
fn harness_row(s: &State, row_view: &HarnessView, index: usize, total: usize, start: Option<&str>, last_on: bool, editable: bool, launch_editable: bool) -> settings_ui::SettingRow {
    let t = &s.theme;
    let id = row_view.id.clone();
    let mut moves = col().key(format!("agent-{id}-move")).gap(0.0).w(22.0);
    let can_up = editable && index > 0;
    let can_down = editable && index + 1 < total;
    moves = moves.child(move_button(t, format!("agent-{id}-up"), icons::CHEVRON_UP, if can_up { t.text_2 } else { t.muted }, format!("Move {} up", row_view.name), can_up, move |s: &mut State| {
        settings_ui::edit(s, |draft| {
            draft.move_harness(index, index.saturating_sub(1));
        });
    }));
    moves = moves.child(move_button(t, format!("agent-{id}-down"), icons::CHEVRON_DOWN, if can_down { t.text_2 } else { t.muted }, format!("Move {} down", row_view.name), can_down, move |s: &mut State| {
        settings_ui::edit(s, |draft| {
            draft.move_harness(index, index + 1);
        });
    }));

    let mut title = row().gap(6.0).center_y().child(text(row_view.name.clone()).font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text));
    if start == Some(id.as_str()) {
        title = title.child(default_chip(t, &id));
    }
    let checking = s.settings.checking.as_deref() == Some(id.as_str());
    let mut detail = row_view.detail.clone();
    if checking {
        detail = format!("{detail} · checking…");
    }
    let mut words = col().gap(2.0).w_full().child(title).child(hint(t, detail.clone()));
    if last_on {
        words = words.child(text("One agent always stays on: a new page needs one to start in.").font(TextStyle::new(12.0, 400.0).lh(16.0)).color(t.muted).wrap());
    }
    let left = el().grow(1.0).min_w(0.0).child(words);

    let mut controls = row().gap(6.0).center_y();
    if row_view.enabled {
        let live = editable && !checking;
        let mut check = crate::ui::icon_button(format!("agent-{id}-check"), icons::REFRESH, &format!("Check {} again", row_view.name), if checking { t.text } else { t.muted }, t);
        if live {
            let asked = id.clone();
            check = check.on_press(move |s: &mut State| s.check_harness(&asked));
        } else {
            check = check.opacity(if checking { 1.0 } else { 0.5 });
        }
        controls = controls.child(check);
    }
    let launch_at = s.settings.launches.iter().position(|launch| launch.saved.id == id);
    let open = launch_at.is_some() && s.settings.launch_open.as_deref() == Some(id.as_str());
    if launch_at.is_some() {
        let gear_id = id.clone();
        let gear = crate::ui::icon_button(format!("agent-{id}-launch"), icons::SETTINGS, &format!("{} launch settings", row_view.name), if open { t.text } else { t.muted }, t)
            .on_press(move |s: &mut State| s.settings.launch_open = if s.settings.launch_open.as_deref() == Some(gear_id.as_str()) { None } else { Some(gear_id.clone()) });
        controls = controls.child(gear);
    }
    let enabled = row_view.enabled;
    let switch_id = id.clone();
    let switch = crate::controls::switch_enabled(
        s,
        format!("agent-{id}-switch"),
        enabled,
        &format!("{} on", row_view.name),
        editable && !last_on,
        move |s: &mut State| {
            let next = !enabled;
            settings_ui::edit(s, |draft| {
                draft.set_harness_enabled(&switch_id, next);
            });
        },
    );
    controls = controls.child(switch);

    let head = row()
        .w_full()
        .min_h(ROW_H)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .child(moves)
        .child(mark(t, row_view))
        .child(left)
        .child(controls);
    let mut body = col().w_full().child(head);
    if open && let Some(launch_at) = launch_at {
        body = body.child(crate::launch_ui::editor(s, launch_at, &row_view.name, launch_editable));
    }
    if let Some((failed_id, message)) = &s.settings.check_error
        && failed_id == &id
    {
        body = body.child(
            row()
                .key(format!("agent-{id}-check-error"))
                .w_full()
                .px(16.0)
                .pb(10.0)
                .gap(6.0)
                .child(icon("bad", icons::WARNING, 13.0, t.danger))
                .child(text(message.clone()).font(theme::small()).color(t.danger).wrap().grow(1.0).min_w(0.0)),
        );
    }
    settings_ui::SettingRow::new(&row_view.name, &format!("{detail}{}", if start == Some(id.as_str()) { " Default" } else { "" }), settings_ui::ruled(t, format!("agent-{id}"), body, index + 1 == total))
}

/// The "Check every … minutes" control under the list.
fn check_minutes_row(s: &State, editable: bool, last: bool) -> settings_ui::SettingRow {
    let t = &s.theme;
    let field = &s.settings.fields.check_minutes;
    let input = TextInput::new(field)
        .label("Check the agents every so many minutes")
        .placeholder("0")
        .width(Some(72.0))
        .read_only(!editable)
        .on_edit(|s: &mut State| &mut s.settings.fields.check_minutes)
        .on_change(|s: &mut State, _tx: &mut rune::Tx| settings_ui::sync(s))
        .build(&s.kit)
        .key("agent-check-minutes");
    let control = row().gap(6.0).center_y().child(input).child(text("minutes").font(theme::small()).color(t.muted));
    let hint = "Every so many minutes in the background. 0 is never: a page still asks when it loads.";
    if crate::ui::NARROW.load(std::sync::atomic::Ordering::Relaxed) {
        return settings_ui::stack_row(t, "agent-check-every".into(), "Check the agents", hint, control, last);
    }
    let line = row()
        .w_full()
        .min_h(ROW_H)
        .px(16.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .child(settings_ui::row_text(t, "Check the agents", hint).grow(1.0).min_w(0.0))
        .child(control);
    settings_ui::SettingRow::new("Check the agents", hint, settings_ui::ruled(t, "agent-check-every".into(), line, last))
}

/// "Use the default order", under the list and only while the saved order differs from the server's.
fn default_order_row(s: &State, editable: bool) -> settings_ui::SettingRow {
    let mut button = Button::new("Use the default order").variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    if editable {
        button = button.on_press(|s: &mut State| {
            settings_ui::edit(s, |draft| {
                draft.reset_harness_order();
            });
        });
    }
    let button = button.build(&s.kit).key("agent-default-order").opacity(if editable { 1.0 } else { 0.5 });
    settings_ui::SettingRow::new("Use the default order", "", row().key("agent-default-order-row").w_full().px(16.0).py(10.0).child(button))
}

/// The agent list's rows, in the web's order: every harness, then the check interval under them.
pub(crate) fn agent_rows(s: &State, editable: bool, launch_editable: bool) -> Vec<settings_ui::SettingRow> {
    let view = view(s);
    let rows = &view.harnesses;
    let start = start_harness(rows);
    let on_count = rows.iter().filter(|row| row.enabled).count();
    let total = rows.len();
    let mut out: Vec<settings_ui::SettingRow> = rows
        .iter()
        .enumerate()
        .map(|(index, row_view)| {
            let last_on = row_view.enabled && on_count == 1;
            harness_row(s, row_view, index, total, start.as_deref(), last_on, editable, launch_editable)
        })
        .collect();
    let custom_order = !view.values().harness_order.is_empty();
    if custom_order {
        out.push(default_order_row(s, editable));
    }
    out.push(check_minutes_row(s, editable, !custom_order));
    out
}

/// One harness status from the server replaces the row that asked for it, on both the draft and the
/// window's own bootstrap rows, so every surface (the sidebar's menu included) reads the fresh verdict.
pub(crate) fn apply_status(s: &mut State, status: HarnessStatus) {
    if let Some(draft) = s.settings.draft.as_mut() {
        draft.refresh_harness(status.clone());
    }
    if let Some(row) = s.harnesses.iter_mut().find(|row| row.id == status.id) {
        *row = status;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn harness(id: &str, enabled: bool, available: bool) -> HarnessView {
        HarnessView { id: id.into(), name: id.into(), enabled, available, detail: "Ready".into() }
    }

    #[test]
    fn the_start_harness_is_the_first_one_on_and_available() {
        let rows = vec![harness("pi", true, false), harness("omp", false, true), harness("claude", true, true), harness("codex", true, true)];
        assert_eq!(start_harness(&rows).as_deref(), Some("claude"));
        assert_eq!(start_harness(&[harness("pi", false, true)]), None);
    }

    #[test]
    fn moving_a_row_up_and_down_stores_the_whole_visible_order_and_resets_cleanly() {
        let mut draft = settings_ui::sample_draft();
        let before: Vec<String> = draft.view().harnesses.iter().map(|row| row.id.clone()).collect();
        assert!(draft.move_harness(2, 1));
        let after: Vec<String> = draft.view().harnesses.iter().map(|row| row.id.clone()).collect();
        assert_eq!(after[1], before[2]);
        assert_eq!(after[2], before[1]);
        assert_eq!(draft.patch()["harnessOrder"], serde_json::json!(after));
        assert!(draft.reset_harness_order());
        assert!(draft.patch().get("harnessOrder").is_none(), "the default order is the empty list, not a rewrite");
    }

    #[test]
    fn a_checked_row_replaces_its_status_without_changing_the_patch() {
        let mut draft = settings_ui::sample_draft();
        let mut fresh = fresh_status("codex");
        fresh.available = true;
        fresh.version = Some("9.9.9".into());
        assert!(draft.refresh_harness(fresh));
        assert!(draft.view().harnesses.iter().any(|row| row.id == "codex" && row.detail == "9.9.9"));
        assert!(!draft.dirty());
    }

    fn fresh_status(id: &str) -> HarnessStatus {
        serde_json::from_value(serde_json::json!({
            "id": id, "displayName": "Codex", "available": false, "capabilities": {}, "accent": "#808080"
        }))
        .unwrap()
    }
}
