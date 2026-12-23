//! Popovers, dialogs, scrims, toasts and tabs enter and leave on the web's motion, frame by frame
//! (`motion.css`: `pop-up`/`pop-down` and their `-leave`, `dialog-in`/`dialog-out`, `scrim-in`/`scrim-out`,
//! `tab-in`; `toasts.css`'s `[data-leaving]`), sampled through real presses on the headless runtime at
//! 120 Hz and compared with the web's keyframes at the same timestamps.
//!
//! The web: what you touch lands on `--spring` (0.38 s, the `linear()` stops, 1.055 at 45 %); leaving is
//! `--dur-hover` (0.12 s) on `--ease-out` and never sprung. A popover settles 6 px from its anchor side while
//! a clip uncovers it from that side; a dialog rises 18 px in and drops 8 px out; neither ever scales.

use awui_view::session::Session;
use rune::{Easing, Runtime};
use serde_json::json;

use crate::State;

pub(crate) const FRAME: f64 = 1.0 / 120.0;

/// `--spring` over `--dur-spring` at `t` seconds (overshoots to 1.055).
pub(crate) fn spring(t: f64) -> f32 {
    Easing::Piecewise(&crate::theme::SPRING_STOPS).eval(((t / 0.38) as f32).clamp(0.0, 1.0))
}

/// `--ease-out` over `d` seconds at `t`.
pub(crate) fn ease_out(t: f64, d: f64) -> f32 {
    crate::theme::EASE_OUT.eval(((t / d) as f32).clamp(0.0, 1.0))
}

/// A keyframe's opacity at progress `p`: CSS clamps an overshooting opacity to 1.
fn shown(p: f32) -> f32 {
    p.clamp(0.0, 1.0)
}

pub(crate) fn fixture(native: &str) -> Session {
    Session::recorded("http://127.0.0.1:1", native, json!({
        "chatId": native, "sessionId": native, "harnessId": "fake", "title": native, "status": "idle",
        "workspace": {"id": "ws", "name": "local", "path": "/tmp/demo"}, "items": [], "pending": [],
        // One permission mode: its chip opens the shared picker popup the audit below times.
        "config": {"permissionModes": [{"id": "ask", "label": "Ask first", "description": "Asks first", "isDefault": true}]}, "capabilities": {"supportsPermissionMode": true}
    }))
}

pub(crate) fn runtime(reduced: bool) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.sidebar_pref = Some(true);
    s.reduced = reduced;
    s.start.harnesses = vec![serde_json::from_value(json!({
        "id": "fake", "displayName": "Fake", "available": true, "accent": "blue",
        "capabilities": {"supportsProjectFolders": true, "supportsModelSelection": true, "supportsPermissionMode": true}
    })).unwrap()];
    s.start.harness = "fake".into();
    s.start.workspace = Some(awui_client::Workspace { id: "ws".into(), name: "local".into(), path: "/tmp/demo".into(), direnv: None });
    s.sessions.workspaces = vec![s.start.workspace.clone().unwrap()];
    for native in ["fake:a", "fake:b"] {
        s.adopt_native_session(fixture(native));
    }
    s.activate_tab(0);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    if reduced {
        rt.set_system_reduced_motion(true);
    }
    for _ in 0..6 {
        rt.frame(0.0);
    }
    settle(&mut rt);
    rt
}

pub(crate) fn settle(rt: &mut Runtime<State>) {
    for _ in 0..80 {
        rt.frame(FRAME);
    }
}

/// One frame of `key`: its presented top, height, width and opacity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shot {
    pub y: f32,
    pub x: f32,
    pub w: f32,
    pub opacity: f32,
}

/// Press `key` as a pointer does, from a settled frame: sample 0 is then the first frame after the one that handled
/// the press, where the browser starts its animations (t = 0).
pub(crate) fn press(rt: &mut Runtime<State>, key: &str) {
    rt.settle_all();
    rt.frame(FRAME);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
}

pub(crate) fn shots(rt: &mut Runtime<State>, key: &str, frames: usize) -> Vec<Option<Shot>> {
    (0..frames).map(|_| {
        rt.frame(FRAME);
        rt.presented(key).map(|(r, o)| Shot { x: r[0], y: r[1], w: r[2], opacity: o })
    }).collect()
}

/// `t | web | rune | err` for one value, and the largest error over the frames where Rune still draws it.
/// Missing presence is compared with the expected value too: an early removal is not a successful fade.
///
/// A presence transition's clock starts at the commit that handled the press, so Rune's first drawn frame is
/// already one frame in, where the browser draws its t = 0 pose: sample `i` is the web at `(i + 1)` frames.
pub(crate) fn table(name: &str, got: &[Option<Shot>], web: impl Fn(f64) -> f32, pick: impl Fn(&Shot) -> f32) -> (String, f32) {
    samples(name, got, web, |shot| Some(shot.map_or(0.0, &pick)))
}

// Once unmounted, an element has zero opacity and no position. Every exit comparison
// pairs its position with a separate opacity table to catch premature removal.
fn exit_position(name: &str, got: &[Option<Shot>], web: impl Fn(f64) -> f32, pick: impl Fn(&Shot) -> f32) -> (String, f32) {
    samples(name, got, web, |shot| shot.map(&pick))
}

#[test]
fn missing_exit_frames_have_zero_opacity_and_no_coordinates() {
    assert_eq!(table("opacity", &[None], |_| 0.5, |s| s.opacity).1, 0.5);
    assert_eq!(exit_position("y", &[None], |_| -6.0, |s| s.y).1, 0.0);
}

fn samples(name: &str, got: &[Option<Shot>], web: impl Fn(f64) -> f32, read: impl Fn(Option<&Shot>) -> Option<f32>) -> (String, f32) {
    let mut out = format!("{name}\n  t(ms)    web     rune    err\n");
    let mut worst = 0.0f32;
    for (i, s) in got.iter().enumerate() {
        let t = (i + 1) as f64 * FRAME;
        let w = web(t);
        if let Some(r) = read(s.as_ref()) {
            worst = worst.max((w - r).abs());
            out += &format!("  {:6.1} {:7.3} {:7.3} {:6.3}\n", t * 1000.0, w, r, r - w);
        } else {
            out += &format!("  {:6.1} {:7.3}  absent\n", t * 1000.0, w);
        }
    }
    out += &format!("  max |err| {worst:.3}\n");
    (out, worst)
}

/// Every family here sampled against the web: (name, report, largest error).
pub(crate) fn audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    // A header menu (`menu-list`: pop-down, then pop-down-leave): 6 px from its anchor, never a scale.
    press(rt, "head-tool-menu");
    let open = shots(rt, "more-menu", 56);
    settle(rt);
    let rest = rt.presented("more-menu").expect("menu open").0;
    add("menu open y", table("menu open: y - rest", &open, |t| -6.0 * (1.0 - spring(t)), |s| s.y - rest[1]));
    add("menu open w", table("menu open: w - rest", &open, |_| 0.0, |s| s.w - rest[2]));
    add("menu open opacity", table("menu open: opacity", &open, |t| shown(spring(t)), |s| s.opacity));
    press(rt, "head-tool-menu");
    let shut = shots(rt, "more-menu", 30);
    add("menu shut y", exit_position("menu shut: y - rest", &shut, |t| -6.0 * ease_out(t, 0.12), |s| s.y - rest[1]));
    add("menu shut opacity", table("menu shut: opacity", &shut, |t| 1.0 - ease_out(t, 0.12), |s| s.opacity));
    // A composer picker (`usePopupMorph`): 8 px toward its chip at 0.96 in 190 ms, back and out in 140 ms.
    // The model picker pours instead (picker_pour.rs).
    let glide = Easing::cubic(0.2, 0.0, 0.0, 1.0);
    let g = move |t: f64, d: f64| glide.eval(((t / d) as f32).clamp(0.0, 1.0));
    press(rt, "permission-chip");
    let open = shots(rt, "perm-menu", 40);
    settle(rt);
    let rest = rt.presented("perm-menu").expect("permission menu open").0;
    add("picker open y", table("picker open: y - rest", &open, |t| 8.0 * (1.0 - g(t, 0.19)), |s| s.y - rest[1]));
    add("picker open opacity", table("picker open: opacity", &open, |t| 0.96 + 0.04 * g(t, 0.19), |s| s.opacity));
    press(rt, "permission-chip");
    let shut = shots(rt, "perm-menu", 30);
    add("picker shut y", exit_position("picker shut: y - rest", &shut, |t| 8.0 * g(t, 0.14), |s| s.y - rest[1]));
    add("picker shut opacity", table("picker shut: opacity", &shut, |t| 1.0 - g(t, 0.14), |s| s.opacity));
    // The shared dialog shell (`dialog-in` 18 px on the spring, `dialog-out` 8 px quick), and its scrim.
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.side_question.turn = Some(1));
    let open: Vec<(Option<Shot>, Option<Shot>)> = (0..56).map(|_| {
        rt.frame(FRAME);
        let at = |k: &str| rt.presented(k).map(|(r, o)| Shot { x: r[0], y: r[1], w: r[2], opacity: o });
        (at("side-question-room"), at("side-question-dim"))
    }).collect();
    settle(rt);
    let rest = rt.presented("side-question-room").expect("dialog open").0;
    let (room, dim): (Vec<_>, Vec<_>) = open.into_iter().unzip();
    add("dialog open y", table("dialog open: y - rest", &room, |t| 18.0 * (1.0 - spring(t)), |s| s.y - rest[1]));
    add("dialog open w", table("dialog open: w - rest", &room, |_| 0.0, |s| s.w - rest[2]));
    add("dialog open opacity", table("dialog open: opacity", &room, |t| shown(spring(t)), |s| s.opacity));
    add("scrim open opacity", table("scrim open: opacity", &dim, |t| Easing::EASE.eval(((t / 0.22) as f32).min(1.0)), |s| s.opacity));
    press(rt, "side-question-close");
    let shut: Vec<(Option<Shot>, Option<Shot>)> = (0..30).map(|_| {
        rt.frame(FRAME);
        let at = |k: &str| rt.presented(k).map(|(r, o)| Shot { x: r[0], y: r[1], w: r[2], opacity: o });
        (at("side-question-room"), at("side-question-dim"))
    }).collect();
    let (room, dim): (Vec<_>, Vec<_>) = shut.into_iter().unzip();
    add("dialog shut y", exit_position("dialog shut: y - rest", &room, |t| 8.0 * ease_out(t, 0.12), |s| s.y - rest[1]));
    add("dialog shut opacity", table("dialog shut: opacity", &room, |t| 1.0 - ease_out(t, 0.12), |s| s.opacity));
    add("scrim shut opacity", table("scrim shut: opacity", &dim, |t| 1.0 - Easing::EASE_OUT.eval(((t / 0.12) as f32).min(1.0)), |s| s.opacity));
    out
}

#[test]
fn popovers_pickers_dialogs_and_scrims_follow_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let checks = audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        // Opacity within 0.01 and positions within 0.05 px of the web at every frame (sub-pixel snapping aside).
        let bound = if name.ends_with("opacity") { 0.01 } else { 0.05 };
        assert!(*worst <= bound, "{name}: {worst} off the web (bound {bound})\n{report}");
    }
}

#[test]
fn reduced_motion_lands_popovers_and_dialogs_without_travel() {
    let mut rt = runtime(true);
    press(&mut rt, "head-tool-menu");
    let open = shots(&mut rt, "more-menu", 30);
    settle(&mut rt);
    let rest = rt.presented("more-menu").expect("menu open").0;
    assert!(open.iter().flatten().all(|s| (s.y - rest[1]).abs() < 0.01 && (s.w - rest[2]).abs() < 0.01), "the menu does not travel: {open:?}");
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.side_question.turn = Some(1));
    let open = shots(&mut rt, "side-question-room", 30);
    settle(&mut rt);
    let rest = rt.presented("side-question-room").expect("dialog open").0;
    assert!(open.iter().flatten().all(|s| (s.y - rest[1]).abs() < 0.01), "the dialog does not rise: {open:?}");
    press(&mut rt, "side-question-close");
    let shut = shots(&mut rt, "side-question-room", 30);
    assert!(shut.iter().flatten().all(|s| (s.y - rest[1]).abs() < 0.01), "the dialog does not drop: {shut:?}");
}

/// The session tabs against the web (`motion.css`'s `tab-in`, `TabStrip.tsx`): a new tab rises 4 px into the strip
/// and fades in over 0.2 s on `--ease-out`; closing one takes it out at once and its neighbours close the gap at once
/// (no exit, no reflow glide: React keeps the other tabs' elements); a tab's menu is a `menu-list` (pop-down on the
/// spring) that unmounts at once on close.
pub(crate) fn tab_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let tabs = rt.state.tab_lifecycle.state.tabs.len();
    press(rt, "tab-new-button");
    let new_key = format!("tab-{tabs}");
    let open = shots(rt, &new_key, 40);
    settle(rt);
    let rest = rt.presented(&new_key).expect("the new tab stands").0;
    add("tab open y", table("tab open: y - rest", &open, |t| 4.0 * (1.0 - ease_out(t, 0.2)), |s| s.y - rest[1]));
    add("tab open opacity", table("tab open: opacity", &open, |t| ease_out(t, 0.2), |s| s.opacity));
    // Close the first tab: the strip reflows at once, so the tab now first stands at the old first slot from frame 0,
    // and the slot past the last tab is empty from frame 0.
    let first = rt.presented("tab-0").expect("a first tab").0;
    let last = format!("tab-{tabs}");
    press(rt, "tab-close-0");
    let moved: Vec<(Option<Shot>, Option<Shot>)> = (0..30).map(|_| {
        rt.frame(FRAME);
        let at = |k: &str| rt.presented(k).map(|(r, o)| Shot { x: r[0], y: r[1], w: r[2], opacity: o });
        (at("tab-0"), at(&last))
    }).collect();
    let (head, tail): (Vec<_>, Vec<_>) = moved.into_iter().unzip();
    add("tab close: first slot x", table("tab close: first slot x - its old x", &head, |_| 0.0, |s| s.x - first[0]));
    add("tab close: first slot opacity", table("tab close: first slot opacity", &head, |_| 1.0, |s| s.opacity));
    add("tab close: left slot opacity", table("tab close: the emptied last slot's opacity", &tail, |_| 0.0, |s| s.opacity));
    // A secondary release opens the same menu as Web `onContextMenu`. A modern view has no
    // extra menu chevron just to reproduce the right-click / Shift+F10 entry points.
    let tab_rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-0") && !e.exiting).expect("the first tab").rect;
    let (x, y) = (tab_rect[0] + tab_rect[2] / 2.0, tab_rect[1] + tab_rect[3] / 2.0);
    rt.pointer_move(x, y);
    rt.button_down(x, y, rune::PointerButton::Secondary);
    rt.button_up(x, y, rune::PointerButton::Secondary);
    let open = shots(rt, "tab-actions-menu", 56);
    settle(rt);
    let rest = rt.presented("tab-actions-menu").expect("tab menu open").0;
    add("tab menu open y", table("tab menu open: y - rest", &open, |t| -6.0 * (1.0 - spring(t)), |s| s.y - rest[1]));
    add("tab menu open opacity", table("tab menu open: opacity", &open, |t| shown(spring(t)), |s| s.opacity));
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.tab_controls.action = None);
    let shut = shots(rt, "tab-actions-menu", 20);
    add("tab menu shut opacity", table("tab menu shut: opacity", &shut, |_| 0.0, |s| s.opacity));
    out
}

#[test]
fn the_active_line_glides_between_selected_tabs_but_reduced_motion_lands_at_once() {
    for (reduced, simple) in [(false, false), (true, false), (false, true)] {
        let mut rt = runtime(reduced);
        if simple { rt.update(|s, _| s.prefs.set_flag("liquidEffects", false)); }
        let first = rt.presented("tab-active-line").expect("the active underline").0;
        let destination_tab = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tab-1")).expect("the second tab").rect;
        let destination_left = destination_tab[0];
        rt.update(|s, _tx| s.activate_tab(1));
        rt.frame(1.0 / 60.0);
        let current = rt.presented("tab-active-line").expect("the line while active changes").0;

        if reduced || simple {
            assert!((current[0] - destination_left).abs() < 0.5, "reduced motion lands the underline at once: {current:?}");
        } else {
            for _ in 0..3 { rt.frame(FRAME); }
            let mid = rt.presented("tab-active-line").unwrap().0;
            assert!((mid[0] - first[0]).abs() < 0.5, "the tail waits while the leading edge moves");
            assert!(mid[2] > first[2], "the face stretches: {mid:?}");
            rt.settle_all();
            settle(&mut rt);
            let landed = rt.presented("tab-active-line").expect("the landed underline").0;
            assert_eq!(landed[2], destination_tab[2]);
            assert!((landed[0] - destination_left).abs() < 0.5, "after settling the underline reaches its target: {landed:?}");
        }
        assert_eq!(rt.elements().iter().filter(|e| e.key.as_deref() == Some("tab-active-line") && !e.exiting).count(), 1, "one indicator, not one line per tab");
    }
}

#[test]
fn tabs_enter_leave_and_reflow_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let checks = tab_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        let bound = if name.ends_with("opacity") { 0.01 } else { 0.05 };
        assert!(*worst <= bound, "{name}: {worst} off the web (bound {bound})\n{report}");
    }
}

/// The sidebar's anchored menus against the web: the harness menu under its row (`.is-row > .harness-menu`) pops down
/// and furls back on `pop-down-leave`; the view menu (`SidebarViewMenu.tsx`, a plain `menu-list`) pops down and is
/// unmounted at once.
pub(crate) fn sidebar_menu_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let opens: [(&str, &str, bool, fn(&mut State)); 2] = [
        ("agent-switch", "sidebar-harness-menu", true, |s| s.nav.harness_menu = true),
        ("view-menu", "classic-view-menu", false, |s| s.nav.view_menu = true),
    ];
    for (anchor, menu, leaves, open_it) in opens {
        if rt.find(anchor).is_none() {
            add(&format!("{menu} anchor present"), (format!("{anchor} is not drawn\n"), f32::INFINITY));
            continue;
        }
        // Opened through its state, as its anchor's press does (a single-harness switch draws no button to press).
        rt.settle_all();
        rt.frame(FRAME);
        rt.update(|s, _| open_it(s));
        let open = shots(rt, menu, 56);
        settle(rt);
        let Some((rest, _)) = rt.presented(menu) else {
            add(&format!("{menu} opens"), (format!("{menu} never opened\n"), f32::INFINITY));
            continue;
        };
        add(&format!("{menu} open y"), table(&format!("{menu} open: y - rest"), &open, |t| -6.0 * (1.0 - spring(t)), |s| s.y - rest[1]));
        add(&format!("{menu} open opacity"), table(&format!("{menu} open: opacity"), &open, |t| shown(spring(t)), |s| s.opacity));
        rt.settle_all();
        rt.frame(FRAME);
        rt.update(|s, _| s.close_pops());
        let shut = shots(rt, menu, 30);
        if leaves {
            add(&format!("{menu} shut y"), exit_position(&format!("{menu} shut: y - rest"), &shut, |t| -6.0 * ease_out(t, 0.12), |s| s.y - rest[1]));
            add(&format!("{menu} shut opacity"), table(&format!("{menu} shut: opacity"), &shut, |t| 1.0 - ease_out(t, 0.12), |s| s.opacity));
        } else {
            add(&format!("{menu} shut opacity"), table(&format!("{menu} shut: opacity"), &shut, |_| 0.0, |s| s.opacity));
        }
    }
    out
}

#[test]
fn send_stop_glyphs_crossfade_at_one_size() {
    let mut rt = runtime(false);
    rt.poll = None;
    rt.settle_all();
    rt.frame(FRAME);
    let idle = rt.presented("composer-send").expect("idle send").0;
    rt.update(|s, _| { s.draft = rune::TextEdit::new("halfdone"); s.working = true; });
    let start: Vec<Option<Shot>> = shots(&mut rt, "send-arrow", 12);
    assert!(start.iter().flatten().any(|s| s.opacity > 0.0 && s.opacity < 1.0), "the arrow leaves: {start:?}");
    let running = rt.presented("composer-send").expect("running box").0;
    assert_eq!(idle, running);
    rt.update(|s, _| s.working = false);
    let stop: Vec<Option<Shot>> = shots(&mut rt, "send-arrow", 12);
    assert!(stop.iter().flatten().any(|s| s.opacity > 0.0 && s.opacity < 1.0), "square returns: {stop:?}");
    let done = rt.presented("composer-send").expect("final send").0;
    assert_eq!(running, done);
    let mut simple = runtime(true);
    simple.update(|s, _| { s.draft = rune::TextEdit::new("halfdone"); s.working = true; });
    simple.frame(FRAME);
    assert_eq!(simple.presented("send-arrow").map(|(_, o)| o), Some(1.0));
    simple.update(|s, _| s.working = false);
    simple.frame(FRAME);
    assert_eq!(simple.presented("send-arrow").map(|(_, o)| o), Some(1.0));
}

#[test]
fn sidebar_menus_pop_and_leave_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let checks = sidebar_menu_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        let bound = if name.ends_with("opacity") { 0.01 } else { 0.05 };
        assert!(*worst <= bound, "{name}: {worst} off the web (bound {bound})\n{report}");
    }
}

/// One frame of a composer chip: its centre's offset from its strip's top, its presented width, its opacity, and the strip's
/// own opacity and top.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChipShot {
    pub dy: f32,
    pub scale: f32,
    pub opacity: f32,
    pub strip_opacity: f32,
    pub strip_y: f32,
}

fn chip_shots(rt: &mut Runtime<State>, key: &str, frames: usize) -> Vec<Option<ChipShot>> {
    (0..frames).map(|_| {
        rt.frame(FRAME);
        let (chip, o) = rt.presented(key)?;
        let (strip, so) = rt.presented("composer-chips")?;
        Some(ChipShot { dy: chip[1] + chip[3] / 2.0 - strip[1], scale: chip[2], opacity: o, strip_opacity: so, strip_y: strip[1] })
    }).collect()
}

fn chip_table(name: &str, got: &[Option<ChipShot>], web: impl Fn(f64) -> f32, pick: impl Fn(&ChipShot) -> f32) -> (String, f32) {
    let shots: Vec<Option<Shot>> = got.iter().map(|c| c.map(|c| Shot { x: 0.0, y: pick(&c), w: 0.0, opacity: 0.0 })).collect();
    table(name, &shots, web, |s| s.y)
}

/// The composer's chips against the web (`composer.css`): a parked paste (`.composer-paste`) and a picture
/// (`.composer-image`) settle in, 10 px up and from 0.97 scale while fading in, over 0.24 s on `--ease-out`; the
/// strip they stand in (`.composer-pastes`, `.composer-images`) has no motion of its own but rides the card's top as the
/// card springs to its new height; removing one is immediate.
pub(crate) fn chip_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let settle_p = |t: f64| ease_out(t, 0.24);
    for (n, (label, key)) in [("first paste", "paste-chip-p1"), ("second paste", "paste-chip-p2")].into_iter().enumerate() {
        rt.settle_all();
        rt.frame(FRAME);
        let card_before = rt.presented("composer-card").expect("the composer card stands").0;
        let id = format!("p{}", n + 1);
        rt.update(move |s, _| s.composer.pastes.push(crate::composer_send::ParkedPaste { id: id.clone(), path: format!("/tmp/{id}.txt"), bytes: 4096, lines: 120 }));
        let mut card_bottoms = Vec::new();
        let got: Vec<Option<ChipShot>> = (0..40).map(|_| {
            let shot = chip_shots(rt, key, 1).pop().flatten();
            card_bottoms.push(rt.presented("composer-card").map(|(r, _)| r[1] + r[3]));
            shot
        }).collect();
        settle(rt);
        let bottom = rt.presented("composer-card").map(|(r, _)| r[1] + r[3]).unwrap_or(0.0);
        let card_bottoms: Vec<Option<ChipShot>> = card_bottoms.into_iter().map(|b| b.map(|b| ChipShot { dy: 0.0, scale: 1.0, opacity: 1.0, strip_opacity: 1.0, strip_y: b - bottom })).collect();
        let (chip, _) = rt.presented(key).expect("the chip stands");
        let strip = rt.presented("composer-chips").expect("the strip stands").0;
        let rest = chip[1] + chip[3] / 2.0 - strip[1];
        add(&format!("{label} y"), chip_table(&format!("{label}: centre y - rest"), &got, |t| 10.0 * (1.0 - settle_p(t)), |c| c.dy - rest));
        // The scale as the presented width over the width at rest.
        add(&format!("{label} scale"), chip_table(&format!("{label}: scale"), &got, |t| 0.97 + 0.03 * settle_p(t), |c| c.scale / chip[2]));
        add(&format!("{label} opacity"), chip_table(&format!("{label}: opacity"), &got, |t| settle_p(t), |c| c.opacity));
        add(&format!("{label} strip opacity"), chip_table(&format!("{label}: the strip's opacity"), &got, |_| 1.0, |c| c.strip_opacity));
        // The card springs to its new height from its bottom edge (`useMorph`: `--spring` over 0.38 s), so the strip at its top
        // starts where the card's top stood and rides it up.
        let card = rt.presented("composer-card").expect("the composer card stands").0;
        let grew = card[3] - card_before[3];
        add(&format!("{label} strip y"), chip_table(&format!("{label}: the strip's top - rest"), &got, |t| grew * (1.0 - spring(t)), |c| c.strip_y - strip[1]));
        add(&format!("{label} card bottom"), chip_table(&format!("{label}: the card's bottom - rest"), &card_bottoms, |_| 0.0, |c| c.strip_y));
    }
    // Removing the second: gone in the next frame.
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| { s.composer.pastes.pop(); });
    let gone = shots(rt, "paste-chip-p2", 20);
    add("paste removed opacity", table("paste removed: opacity", &gone, |_| 0.0, |s| s.opacity));
    out
}

/// A single extra draft line moves only the card's top on the web spring, keeping its bottom fixed. Removing
/// that line is the quick, unsprung exit instead. Simple motion shows both final heights in their first frame.
#[test]
fn composer_draft_height_stays_bottom_anchored_and_shrinks_without_a_spring() {
    let mut rt = runtime(false);
    rt.poll = None;
    rt.settle_all();
    rt.frame(FRAME);
    settle(&mut rt);
    let idle = rt.presented("composer-card").expect("the composer stands").0;
    rt.update(|s, _| s.draft.replace_text("first line\nsecond line"));
    let grown: Vec<Option<[f32; 4]>> = (0..12).map(|_| { rt.frame(FRAME); rt.presented("composer-card").map(|(rect, _)| rect) }).collect();
    settle(&mut rt);
    rt.frame(1.0 / 60.0);
    settle(&mut rt);
    let tall = rt.presented("composer-card").expect("the taller composer stands").0;
    assert!(tall[3] > idle[3], "a new line grows the card");
    let start = grown[0].expect("an initial growth frame");
    assert_ne!(tall[1], start[1], "a new draft line moves the top edge");
    assert!(start[1] > tall[1], "top starts below the resting one and grows upwards: initial={idle:?} start={start:?} final={tall:?}");
    let topcurve: Vec<Option<Shot>> = grown.iter().map(|rect| to_shot(*rect, |r| ((r[3] - idle[3]) / (tall[3] - idle[3])) * 100.0)).collect();
    let _ = start;
    assert_eq!(grown.len(), topcurve.len());
    fn to_shot(rect: Option<[f32; 4]>, pick: impl Fn([f32; 4]) -> f32) -> Option<Shot> { rect.map(|r| Shot { y: pick(r), x: r[0], w: r[2], opacity: 1.0 }) }
    let bottoms: Vec<Option<Shot>> = grown.iter().map(|rect| to_shot(*rect, |r| r[1] + r[3])).collect();
    let top = table("draft growth: top travel", &topcurve, |t| spring(t) * 100.0, |s| s.y);
    let bottom = table("draft growth: bottom - rest", &bottoms, |_| idle[1] + idle[3], |s| s.y);
    assert!(top.1 < 0.05, "{}\n{}", top.0, bottom.0);
    assert!(bottom.1 < 0.05, "{}\n{}", top.0, bottom.0);

    let mut rt = runtime(false);
    rt.update(|s, _| s.draft.replace_text("first line\nsecond line"));
    rt.settle_all();
    rt.frame(FRAME);
    settle(&mut rt);
    let settled_height = rt.presented("composer-card").expect("settled before deleting a draft line").0[3];
    rt.update(|s, _| s.draft.replace_text("first line"));
    let start_h = settled_height;
    rt.frame(0.0);
    let shrinking: Vec<Option<[f32; 4]>> = (0..20).map(|_| { rt.frame(FRAME); rt.presented("composer-card").map(|(rect, _)| rect) }).collect();
    let last = shrinking.last().and_then(|shot| shot.map(|r| r[3])).unwrap_or(0.0);
    assert!(last < start_h, "draft removal shrinks the composer: {shrinking:?}");
    assert!(shrinking.iter().flatten().all(|r| r[1] + r[3] >= idle[1] + idle[3] - 0.05), "bottom stays fixed while shrinking: {shrinking:?}");
    assert!(shrinking.iter().flatten().all(|r| r[3] <= start_h), "shrinking never springs past the original height: {shrinking:?}");
    assert!(shrinking.iter().flatten().any(|r| r[3] < start_h && r[3] > last), "quick leave has intermediate frames: {shrinking:?}");

    let mut simple = runtime(true);
    simple.settle_all();
    simple.frame(FRAME);
    let before = simple.presented("composer-card").expect("the simple composer stands").0;
    simple.update(|s, _| s.draft.replace_text("first line\nsecond line"));
    simple.frame(FRAME);
    let after = simple.presented("composer-card").expect("the simple grown composer stands").0;
    assert!(after[3] > before[3]);
    assert!((after[1] + after[3] - before[1] - before[3]).abs() < 0.01);
    simple.update(|s, _| s.draft.replace_text("first line"));
    simple.frame(FRAME);
    let shrunk = simple.presented("composer-card").expect("the simple shrunk composer stands").0;
    assert!((shrunk[3] - before[3]).abs() < 0.01);
}

#[test]
fn composer_chips_settle_in_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let checks = chip_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        let bound = if name.ends_with("opacity") || name.ends_with("scale") { 0.01 } else { 0.05 };
        assert!(*worst <= bound, "{name}: {worst} off the web (bound {bound})\n{report}");
    }
}

/// The status island against the web: it wells up from the dock's edge at half its size while it fades in over
/// 0.18 s on `--ease-out`, its foot staying where it belongs, and a prompt queued while its queue is open fades in alone on the same clock.
pub(crate) fn stack_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let grow = |t: f64| ease_out(t, 0.18);
    rt.settle_all();
    rt.frame(FRAME);
    // A run is going, so the queue waits (an idle chat sends it at once).
    rt.update(|s, _| { s.working = true; s.queue.follow_up.push("then the docs".into()); s.queued = crate::queue_ui::rows(&s.queue); });
    let mut boxes = Vec::new();
    let island: Vec<Option<Shot>> = (0..40).map(|_| {
        rt.frame(FRAME);
        rt.presented("status-island").map(|(r, o)| { boxes.push(r); Shot { x: r[0], y: r[1], w: r[2], opacity: o } })
    }).collect();
    settle(rt);
    let rest = rt.presented("status-island").expect("the island stands").0;
    assert!(boxes[0][2] < rest[2] * 0.75 && boxes.iter().any(|r| r[2] > rest[2] * 0.75 && r[2] < rest[2] * 0.95), "it wells up: {boxes:?}");
    assert!(boxes.iter().all(|r| (r[1] + r[3] - rest[1] - rest[3]).abs() < 0.05), "from its foot: {boxes:?}");
    add("island opacity", table("island: opacity", &island, grow, |s| s.opacity));
    rt.update(|s, _| s.island.open = true);
    settle(rt);
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| { s.queue.follow_up.push("and the changelog".into()); s.queued = crate::queue_ui::rows(&s.queue); });
    let second = format!("queued-{}-1", rt.state.queued.get(1).expect("a second queued row").id);
    let second = shots(rt, &second, 40);
    add("second row opacity", table("second queued row: opacity", &second, grow, |s| s.opacity));
    out
}

#[test]
fn the_status_island_fades_in_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    // The app's poll hook re-reads the recorded (idle) session's queue every frame; this one holds what the test sets.
    rt.poll = None;
    let checks = stack_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        let bound = if name.ends_with("opacity") { 0.01 } else { 0.05 };
        assert!(*worst <= bound, "{name}: {worst} off the web (bound {bound})\n{report}");
    }
}

/// A chevron's turn over `frames` frames, as a share of `full` radians.
fn turns(rt: &mut Runtime<State>, key: &str, full: f32, frames: usize) -> Vec<Option<Shot>> {
    (0..frames).map(|_| {
        rt.frame(FRAME);
        rt.presented_pose(key).map(|p| Shot { x: 0.0, y: p.rotation() / full, w: 0.0, opacity: 1.0 })
    }).collect()
}

/// Chevrons outside the transcript against the web: a pill trigger's (`.pill-trigger > .icon:last-child`, the composer's
/// chips) turns half a turn over 150 ms on `--ease-out` both ways; a disclosure's (`.fold-chevron`, here the status
/// island's pill) turns on `--spring` over `--dur-open` both ways.
pub(crate) fn chevron_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let pi = std::f32::consts::PI;
    // The effort chip's chevron.
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.effort_open = true);
    let open = turns(rt, "effort-chevron", pi, 30);
    add("pill chevron open", table("pill chevron open: share of its half turn", &open, |t| ease_out(t, 0.15), |s| s.y));
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.close_pops());
    let shut = turns(rt, "effort-chevron", pi, 30);
    add("pill chevron shut", table("pill chevron shut: share of its half turn", &shut, |t| 1.0 - ease_out(t, 0.15), |s| s.y));
    // The island's chevron, up while it is shut: the island needs a row (a queued prompt, held with the poll hook off).
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| { s.working = true; s.queue.follow_up.push("then the docs".into()); s.queued = crate::queue_ui::rows(&s.queue); });
    settle(rt);
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.island.open = true);
    let unfold = turns(rt, "island-chevron", pi, 56);
    add("disclosure chevron open", table("island chevron: share of its half turn", &unfold, |t| 1.0 - spring(t), |s| s.y));
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.island.open = false);
    let fold = turns(rt, "island-chevron", pi, 56);
    add("disclosure chevron shut", table("island chevron back: share of its half turn", &fold, spring, |s| s.y));
    out
}

#[test]
fn chevrons_outside_the_transcript_turn_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    rt.poll = None;
    let checks = chevron_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        assert!(*worst <= 0.005, "{name}: {worst} of a half turn off the web\n{report}");
    }
}

/// A press against the web (`motion.css`'s `:active` rules): an icon button gives to `--pill-press` (0.96) over
/// `--dur-press` on `--spring-press` while held, and comes back on `--spring` over 0.38 s when let go.
pub(crate) fn press_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    let key = "tab-new-button";
    rt.settle_all();
    rt.frame(FRAME);
    let rest = rt.presented(key).expect("the button stands").0;
    let (x, y) = rt.find(key).expect("the button is drawn");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    let down = shots(rt, key, 30);
    let press = Easing::Piecewise(&crate::theme::SPRING_PRESS_STOPS);
    add("press down", table("press down: scale", &down, |t| 1.0 - 0.04 * press.eval(((t / 0.22) as f32).min(1.0)), |s| s.w / rest[2]));
    // Let go away from it, so the press does not open a tab.
    rt.pointer_move(x, y + 200.0);
    rt.pointer_up(x, y + 200.0);
    let up = shots(rt, key, 50);
    add("press up", table("press up: scale", &up, |t| 0.96 + 0.04 * spring(t), |s| s.w / rest[2]));
    out
}

#[test]
fn a_press_gives_and_springs_back_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let checks = press_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        assert!(*worst <= 0.002, "{name}: {worst} off the web's scale\n{report}");
    }
}

/// A notice against the web (`toasts.css`): it arrives on `toast-in` (10 px above its slot and transparent, on `--spring`
/// over `--dur-open`, whose opacity the browser clamps), and a dismissed one sinks 10 px on the card's `transform`
/// and fades over `--dur-enter` on `--ease-out` (`[data-leaving]`: leaving is never sprung).
pub(crate) fn toast_audit(rt: &mut Runtime<State>) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    rt.settle_all();
    rt.frame(FRAME);
    rt.update(|s, _| s.toasts.push("bg", "Background chat finished", crate::toasts::Kind::Ok, 0.0));
    let id = rt.state.toasts.toasts.first().expect("the notice is queued").id.clone();
    let key = format!("toast-{id}");
    let arrive = shots(rt, &key, 56);
    settle(rt);
    let rest = rt.presented(&key).expect("the notice stands").0;
    add("toast in y", table("toast in: y - rest", &arrive, |t| -10.0 * (1.0 - spring(t)), |s| s.y - rest[1]));
    add("toast in opacity", table("toast in: opacity", &arrive, |t| shown(spring(t)), |s| s.opacity));
    rt.settle_all();
    rt.frame(FRAME);
    let now = rt.state.wall_now();
    rt.update(move |s, _| s.toasts.dismiss(&id, now));
    let leave = shots(rt, &key, 21);
    add("toast out y", exit_position("toast out: y - rest", &leave, |t| 10.0 * ease_out(t, 0.18), |s| s.y - rest[1]));
    add("toast out opacity", table("toast out: opacity", &leave, |t| 1.0 - ease_out(t, 0.18), |s| s.opacity));
    out
}

#[test]
fn toasts_arrive_and_leave_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    rt.poll = None;
    let checks = toast_audit(&mut rt);
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        assert!(*worst <= 0.01, "{name}: {worst} off the web\n{report}");
    }
}

/// A pane beside the chat against the web (`motion.css`'s `pane-in`/`pane-out`): it lands 16 px in from its edge and fades
/// in on `--spring` over `--dur-spring`, and leaves 16 px back out fading over `--dur-hover` on `--ease-out`.
pub(crate) fn pane_audit(rt: &mut Runtime<State>, open: &str, close: &str, key: &str) -> Vec<(String, String, f32)> {
    let mut out = Vec::new();
    let mut add = |name: &str, (table, worst): (String, f32)| out.push((name.to_string(), table, worst));
    press(rt, open);
    let arrive = shots(rt, key, 50);
    settle(rt);
    let rest = rt.presented(key).unwrap_or_else(|| panic!("{key} stands")).0;
    add(&format!("{key} in x"), table(&format!("{key} in: x - rest"), &arrive, |t| 16.0 * (1.0 - spring(t)), |s| s.x - rest[0]));
    add(&format!("{key} in opacity"), table(&format!("{key} in: opacity"), &arrive, |t| shown(spring(t)), |s| s.opacity));
    press(rt, close);
    let leave = shots(rt, key, 16);
    add(&format!("{key} out x"), exit_position(&format!("{key} out: x - rest"), &leave, |t| 16.0 * ease_out(t, 0.12), |s| s.x - rest[0]));
    add(&format!("{key} out opacity"), table(&format!("{key} out: opacity"), &leave, |t| 1.0 - ease_out(t, 0.12), |s| s.opacity));
    out
}

#[test]
fn panes_land_and_leave_as_the_web_frame_by_frame() {
    let mut rt = runtime(false);
    let mut checks = pane_audit(&mut rt, "head-tool-context", "collapse-context", "context-panel");
    checks.extend(pane_audit(&mut rt, "head-tool-terminal", "close-terminal", "file-slot-terminal"));
    let report: String = checks.iter().map(|(_, t, _)| t.as_str()).collect();
    println!("{report}");
    for (name, _, worst) in &checks {
        assert!(*worst <= 0.02, "{name}: {worst} off the web\n{report}");
    }
}
