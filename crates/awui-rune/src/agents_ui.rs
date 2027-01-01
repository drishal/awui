//! Settings → Agents' harness list (`AgentList.tsx`, `settings.css`'s `.agent-*`): each harness in the
//! dialog's order with its mark, name, status and switch, a grip's ↑/↓ to move it one place, Check again
//! (the server's own probe, its answer applied to the row), and the gear that unfurls its launch. The
//! first harness that is on and available (else the first that is on) is where awui starts. The check
//! interval below the list and "Use the default order" are the same draft as the rest of the form: Save
//! sends `harnessOrder`, `harnessesOff` and `harnessCheckMinutes` together. A harness that is off is
//! never started or probed; the last one on cannot be turned off, because a new page needs one to start in.
//!
//! The order and the refusal rules are `awui_view::settings::SettingsDraft`, the web's own logic ported;
//! this module owns only the rows and their controls.

use awui_client::HarnessStatus;
use awui_view::settings::{HarnessView, SettingsView};
use rune::{Drag, El, KeyEvent, Phase, TextStyle, col, el, row, text, SurfaceFit};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::settings_ui;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};
use crate::State;

/// `.agent-row-head`: a compact line in its own inset well, not the form's full 64 px row.
const HEAD_H: f32 = 38.0;
const MARK: f32 = 18.0;
const LIFT_PX: f32 = 4.0;
const INTRO: &str = "The harnesses awui offers, in the order every menu shows them. Drag one by its grip (or press ↑/↓ on it) to move it; the first one on is where awui starts. One that is off is never started or probed and leaves every menu; a chat already running keeps going. Applies when saved, no restart.";

/// The pointer half of one harness-row drag; the view reads its first boxes, then the same
/// nearest-slot rule as the model favourites decides where it would land.
#[derive(Clone, Debug)]
pub struct HarnessDrag {
    pub ids: Vec<String>,
    pub from: usize,
    pub dy: f32,
    pub to: usize,
    pub active: bool,
    pub rects: Vec<(f32, f32)>,
}

fn drag_slot(rects: &[(f32, f32)], from: usize, dy: f32) -> usize {
    let (top, height) = rects[from];
    let dragged = top + dy + height / 2.0;
    let mut slot = from;
    let mut nearest = f32::INFINITY;
    for (i, (top, height)) in rects.iter().enumerate() {
        let distance = (top + height / 2.0 - dragged).abs();
        if distance < nearest { slot = i; nearest = distance; }
    }
    slot
}

fn drag_shift(drag: &HarnessDrag, index: usize) -> f32 {
    if index == drag.from { return drag.dy; }
    let height = drag.rects.get(drag.from).map_or(0.0, |r| r.1) + 4.0;
    if drag.from < drag.to && index > drag.from && index <= drag.to { -height }
    else if drag.to < drag.from && index >= drag.to && index < drag.from { height }
    else { 0.0 }
}

fn commit_move(s: &mut State, from: usize, to: usize) {
    settings_ui::edit(s, |draft| { draft.move_harness(from, to); });
}

fn view(s: &State) -> SettingsView {
    match &s.settings.draft {
        Some(draft) => draft.view(),
        None => settings_ui::sample_draft().view(),
    }
}

/// The harness awui starts in: the first one that is on and available, else the first one on,
/// as the web's `startHarnessOf` does when every enabled harness is unavailable.
pub(crate) fn start_harness(rows: &[HarnessView]) -> Option<String> {
    rows.iter().filter(|row| row.enabled).find(|row| row.available).or_else(|| rows.iter().find(|row| row.enabled)).map(|row| row.id.clone())
}

/// The harness's own mark, or the first letter of its name in the same tile when it has none.
fn mark(t: &Theme, harness: &HarnessView) -> El {
    let tile = el().key("mark").size(MARK, MARK).center();
    match crate::harness_mark::mark(&harness.id) {
        Some(pixels) => tile.child(el().key("mark-pixels").size(18.0, 18.0).pixels_fit(&pixels, SurfaceFit::Fit).pixels_tint(t.text_2)),
        None => {
            let letter = harness.name.chars().next().map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default();
            tile.child(text(letter).font(TextStyle::new(11.5, 600.0).lh(14.0)).color(t.text_2))
        }
    }
}

/// `.agent-grip`: the pressed row follows the pointer while its neighbours step aside; the
/// keyboard path is the same move, with Home/End as the web's whole-list destinations.
fn grip(t: &Theme, id: &str, index: usize, ids: &[String], name: &str, editable: bool) -> El {
    let key = format!("agent-{id}-grip");
    let ids: std::sync::Arc<[String]> = ids.to_vec().into();
    let total = ids.len();
    let rows = row_boxes(&ids);
    let drop_grip = format!("agent-{id}-grip");
    let captured = ids.clone();
    let start = rows.clone();
    let mut button = el()
        .key(key.clone())
        .role("button")
        .label(format!("Move {name}, {} of {total}. Drag, or ↑/↓, to move it · the first one on is where awui starts", index + 1))
        .focusable(editable)
        .size(24.0, 36.0)
        .radius(4.0)
        .center()
        .hover(t.hover())
        .opacity(if editable { 1.0 } else { 0.4 });
    if editable {
        button = button.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut rune::Tx| match d.phase {
            Phase::Down => s.agent_drag = Some(HarnessDrag { ids: captured.to_vec(), from: index, dy: 0.0, to: index, active: false, rects: start.to_vec() }),
            Phase::Move => {
                let Some(drag) = s.agent_drag.as_mut().filter(|drag| drag.from == index && drag.ids.as_slice() == captured.as_ref()) else { return };
                let first = drag.rects.first().copied().unwrap_or((0.0, 0.0));
                let last = drag.rects.last().copied().unwrap_or((0.0, 0.0));
                let own = drag.rects.get(index).copied().unwrap_or((0.0, 0.0));
                drag.dy = d.dy.clamp(first.0 - own.0, last.0 + last.1 - own.0 - own.1);
                if d.dy.abs() >= LIFT_PX { drag.active = true; }
                drag.to = drag_slot(&drag.rects, drag.from, drag.dy);
                tx.animated();
            }
            Phase::Up => {
                let Some(drag) = s.agent_drag.take() else { return };
                if !drag.active { return; }
                if d.cancelled() || drag.from != index || drag.ids.as_slice() != captured.as_ref() { tx.instant(); return; }
                commit_move(s, drag.from, drag.to);
                tx.focus(drop_grip.clone(), true);
                tx.instant();
            }
        });
    }
    let keyboard_ids = rows;
    let refocus = format!("agent-{id}-grip");
    button.on_key(move |s: &mut State, key: &KeyEvent, tx: &mut rune::Tx| {
        if key.key == rune::Key::Escape && s.agent_drag.as_ref().is_some_and(|drag| drag.active) {
            s.agent_drag = None;
            tx.instant();
            tx.cancel_pointer();
            return true;
        }
        let dest = match key.key {
            rune::Key::Up if index > 0 => index - 1,
            rune::Key::Down if index + 1 < total => index + 1,
            rune::Key::Home => 0,
            rune::Key::End => total.saturating_sub(1),
            _ => return false,
        };
        if !editable || keyboard_ids.len() != total { return false; }
        commit_move(s, index, dest);
        tx.focus(refocus.clone(), true);
        tx.instant();
        true
    }).child(icon("grip-glyph", icons::GRIP, 14.0, t.muted))
}

/// The row boxes at build time, including a sensible first-frame size before layout is memoized.
fn row_boxes(ids: &[String]) -> std::sync::Arc<[(f32, f32)]> {
    ids.iter().map(|id| rune::memo::layout_with(&format!("agent-{id}-row"), |r| (r[1], r[3])).unwrap_or((0.0, 52.0))).collect()
}

/// The "Default" chip beside the start harness's name (`.agent-default`).
fn default_chip(t: &Theme, id: &str) -> El { start_chip(t, format!("agent-{id}-default"), "Default") }

/// The same chip in the first run's words ("Starts first").
pub(crate) fn start_chip(t: &Theme, key: String, words: &str) -> El {
    el()
        .key(key)
        .h(17.0)
        .px(7.0)
        .radius(999.0)
        .fill(t.accent.alpha(0.16))
        .center()
        .child(text(words.to_string()).font(TextStyle::new(11.0, 600.0).lh(14.0)).color(t.accent))
}

fn hint(t: &Theme, words: String) -> El {
    text(words).font(TextStyle::new(12.5, 400.0).lh(18.75)).color(t.muted).truncate()
}

/// `.ghost-icon`: 32 px with the web's 14 px stroke, not the 28 px button's usual 16 px one.
fn ghost(t: &Theme, key: String, glyph: crate::icons::Glyph, label: &str, ink: rune::Color, live: bool) -> El {
    let mut control = el().key(key).role("button").label(label.to_string()).focusable(live).size(32.0, 32.0).radius(8.0).hover(t.hover()).center().child(icon("glyph", glyph, 14.0, ink));
    if !live { control = control.opacity(0.5); }
    control
}

/// One harness row: the moves, its mark and words, Check again, the launch gear, and the switch. The gear
/// and the launch editor are `launch_ui`'s; this row only decides where they sit, exactly as the web's.
fn harness_row(s: &State, row_view: &HarnessView, index: usize, ids: &[String], start: Option<&str>, last_on: bool, editable: bool, launch_editable: bool) -> El {
    let t = &s.theme;
    let id = row_view.id.clone();
    let dragged = s.agent_drag.as_ref().filter(|drag| drag.active && drag.ids.as_slice() == ids);
    let offset = dragged.map_or(0.0, |drag| drag_shift(drag, index));
    let lifted = dragged.is_some_and(|drag| drag.from == index);
    let mut title = row().gap(8.0).center_y().child(text(row_view.name.clone()).font(TextStyle::new(14.0, 500.0).lh(21.0)).color(t.text).truncate());
    if start == Some(id.as_str()) {
        title = title.child(default_chip(t, &id));
    }
    let checking = s.settings.checking.as_deref() == Some(id.as_str());
    let mut detail = row_view.detail.clone();
    if checking {
        detail = format!("{detail} · checking…");
    }
    let ink = if row_view.available || !row_view.enabled { t.muted } else { theme::srgb_mix(t.warn, t.muted, 0.2) };
    let words = col().gap(2.0).min_w(0.0).child(title).child(hint(t, detail.clone()).color(ink));
    let left = el().grow(1.0).min_w(0.0).child(row().gap(10.0).center_y().child(mark(t, row_view)).child(words)).opacity(if row_view.enabled { 1.0 } else { 0.5 });
    let mut controls = row().gap(10.0).center_y();
    if row_view.enabled {
        let live = editable && !checking;
        let mut check = ghost(t, format!("agent-{id}-check"), icons::REFRESH, &format!("Check {} again", row_view.name), if checking { t.text } else { t.muted }, live);
        if live {
            let asked = id.clone();
            check = check.on_press(move |s: &mut State| s.check_harness(&asked));
        }
        controls = controls.child(check);
    }
    let launch_at = s.settings.launches.iter().position(|launch| launch.saved.id == id);
    let open = launch_at.is_some() && s.settings.launch_open.as_deref() == Some(id.as_str());
    if launch_at.is_some() {
        let gear_id = id.clone();
        let gear = ghost(t, format!("agent-{id}-launch"), icons::SETTINGS, &format!("{} launch settings", row_view.name), if open { t.accent } else { t.muted }, true)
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
        .key(format!("agent-{id}-head"))
        .w_full()
        .min_h(HEAD_H)
        .pl(4.0)
        .pr(12.0)
        .py(6.0)
        .gap(10.0)
        .center_y()
        .child(grip(t, &id, index, ids, &row_view.name, editable))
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
    let row = el()
        .key(format!("agent-{id}-row"))
        .w_full()
        .radius(8.0)
        .fill(if lifted { t.card() } else { t.bg })
        .border(1.0, if lifted { t.border } else { t.hairline() })
        .offset(0.0, offset)
        .offset_motion(if lifted { rune::Anim::INSTANT } else { theme::SPRING_CURVE.into() })
        .frame_motion(theme::ENTER)
        .child(body);
    if lifted { row.shadow(2.0, 6.0, t.shadow_near()).shadow(16.0, 40.0, t.shadow_far()).scale(1.01).paint_order(2) } else { row }
}

/// The "Check every … minutes" control under the list.
fn check_minutes_row(s: &State, editable: bool) -> El {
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
    let control = if crate::ui::narrow() {
            col().key("agent-check-line").w_full().gap(8.0)
                .child(row().gap(8.0).center_y().child(text("Check every").font(theme::small()).color(t.muted)).child(input))
                .child(text("minutes in the background (0 is never; a page still asks when it loads)").w_full().font(TextStyle::new(12.5,400.0).lh(17.0)).color(t.muted).wrap().min_w(0.0))
        } else {
            row().key("agent-check-line").w_full().gap(8.0).center_y().flex_wrap()
                .child(text("Check every").font(theme::small()).color(t.muted)).child(input)
                .child(text("minutes in the background (0 is never; a page still asks when it loads)").font(TextStyle::new(12.5,400.0).lh(17.0)).color(t.muted).wrap().grow(1.0).min_w(0.0))
        };
    let line = row().w_full().min_h(36.0).center_y().child(control);
    el().key("agent-check-every").w_full().child(line)
}

/// "Use the default order", under the list and only while the saved order differs from the server's.
fn default_order_row(s: &State, editable: bool) -> El {
    let mut button = Button::new("Use the default order").variant(ButtonVariant::Neutral).control_size(ControlSize::Small);
    if editable {
        button = button.on_press(|s: &mut State| {
            settings_ui::edit(s, |draft| {
                draft.reset_harness_order();
            });
        });
    }
    let button = button.build(&s.kit).key("agent-default-order").opacity(if editable { 1.0 } else { 0.5 });
    row().key("agent-default-order-row").w_full().py(10.0).child(button)
}

/// The "Your agents" block, in the same form-row group as Instances, with its separated harness
/// wells rather than the form's full-width row dividers (`AgentList.tsx`).
pub(crate) fn agent_list(s: &State, editable: bool, launch_editable: bool) -> settings_ui::SettingRow {
    let view = view(s);
    let rows = &view.harnesses;
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    let start = start_harness(rows);
    let on_count = rows.iter().filter(|row| row.enabled).count();
    let custom_order = !view.values().harness_order.is_empty();
    let mut list = col().key("agent-list").w_full().gap(6.0).mt(2.0);
    let mut entries = col().w_full().gap(4.0);
    for (index, row) in rows.iter().enumerate() {
        entries = entries.child(harness_row(s, row, index, &ids, start.as_deref(), row.enabled && on_count == 1, editable, launch_editable));
    }
    entries = entries.child(check_minutes_row(s, editable));
    if custom_order { entries = entries.child(default_order_row(s, editable)); }
    list = list.child(entries);
    let t = &s.theme;
    // .settings-pane .form-row.is-stack: the final pane rule is 14/18 with 13.5 / 12 type.
    let intro = col().gap(2.0)
        .child(text("Your agents").font(TextStyle::new(13.5, 500.0).lh(20.25)).color(t.text))
        .child(text(INTRO).font(TextStyle::new(12.0, 400.0).lh(16.8)).color(t.muted).wrap());
    let group = col().w_full().px(18.0).py(14.0).gap(10.0).child(intro).child(list);
    settings_ui::SettingRow::new("Your agents", INTRO, settings_ui::ruled(t, "agent-list-row".into(), group, false))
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
        assert_eq!(start_harness(&[harness("pi", true, false), harness("omp", true, false)]).as_deref(), Some("pi"), "without an available harness the first enabled row is still the default");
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
