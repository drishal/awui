//! Responsive sidebar/rail, sidebar width persistence, and pane resize handles proved through the
//! real Rune runtime: drag a handle, hit the 360 px chat floor, settle, reset, and rebuild from prefs.
use super::*;
use rune::{Key, KeyEvent, Mods, Runtime};

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.player.no_stream = true;
    s.settings_kicked = true;
    Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0))
}

fn sidebar_state(prefs: prefs::Prefs) -> State {
    let mut s = State::new();
    s.prefs = prefs;
    s.player.no_stream = true;
    s.settings_kicked = true;
    s.apply_listing(&s.sessions.clone());
    s
}

fn frame(rt: &mut Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(0.0);
    }
}

/// Wait out the sidebar's 180 ms layout animation and its completion commit.
fn age_sidebar_anim(rt: &mut Runtime<State>) {
    for _ in 0..36 { rt.frame(1.0 / 60.0); }
    frame(rt, 2);
}

fn key(key: Key, shift: bool) -> KeyEvent {
    KeyEvent { key, mods: Mods { shift, ..Mods::default() } }
}

fn has_key(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect)
}

fn separator(rt: &Runtime<State>, label: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.role == "separator" && e.label.as_deref() == Some(label) && !e.exiting).map(|e| e.rect)
}

fn drag_handle(rt: &mut Runtime<State>, at: [f32; 4], dx: f32, release: bool) {
    let (x, y) = (at[0] + at[2] / 2.0, at[1] + at[3] / 2.0);
    rt.pointer_down(x, y);
    frame(rt, 1);
    rt.pointer_move(x + dx, y);
    frame(rt, 1);
    if release {
        rt.pointer_up(x + dx, y);
        frame(rt, 2);
    }
}

#[test]
fn rail_stays_in_the_auto_fold_range_and_keeps_a_way_back() {
    for (width, rail, expanded) in [(1000.0, false, false), (1150.0, true, false), (1280.0, false, true)] {
        let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), width, 800.0);
        frame(&mut rt, 3);
        assert_eq!(has_key(&rt, "sidebar-rail"), rail, "rail at {width}");
        assert_eq!(has_key(&rt, "sidebar-resizer"), expanded, "expanded sidebar at {width}");
        if width == 1000.0 {
            assert!(has_key(&rt, "header-expand-sidebar"), "below the rail the header offers expand at {width}");
            assert!(!rt.state.prefs.flag("sidebarCollapsed"), "auto-fold does not write the manual hide preference");
        }
        if width == 1150.0 {
            assert!(!has_key(&rt, "header-expand-sidebar"), "the rail owns the only expand button at {width}");
        }
    }
}

#[test]
fn narrow_reopen_survives_the_auto_range_and_refolds_on_reentry() {
    // 1150: auto-folded with the rail visible; expanding keeps the panel through another auto-range width.
    let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), 1150.0, 800.0);
    frame(&mut rt, 3);
    assert!(has_key(&rt, "sidebar-rail"));
    rt.click_by_role("button", "Expand sidebar");
    age_sidebar_anim(&mut rt);
    assert!(has_key(&rt, "sidebar-resizer"), "expanded after the rail's Expand sidebar");
    assert!(rt.state.prefs.number("sidebarWidth").is_none(), "expanding is not a width change");
    assert!(rt.state.prefs.number("sidebarCollapsed").is_none() && !rt.state.prefs.flag("sidebarCollapsed"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("collapse-sidebar") && e.focused), "focus follows to the collapse button");

    rt.set_viewport((1000.0, 800.0), 1.0);
    frame(&mut rt, 3);
    assert!(has_key(&rt, "sidebar-resizer"), "a narrow reopen lasts while the window stays in the auto-fold range");

    rt.set_viewport((1200.0, 800.0), 1.0);
    frame(&mut rt, 3);
    assert!(has_key(&rt, "sidebar-resizer"), "widening past 1199 keeps the panel");

    rt.set_viewport((1000.0, 800.0), 1.0);
    frame(&mut rt, 3);
    assert!(!has_key(&rt, "sidebar-resizer"), "leaving and re-entering the auto range re-folds the panel");
    assert!(has_key(&rt, "header-expand-sidebar"));

    // 1000: the header expand button is the only way back; collapsing returns focus to it.
    rt.click_by_role("button", "Expand sidebar");
    age_sidebar_anim(&mut rt);
    assert!(has_key(&rt, "sidebar-resizer"));
    rt.click_by_role("button", "Collapse sidebar");
    age_sidebar_anim(&mut rt);
    assert!(!has_key(&rt, "sidebar-resizer"), "manual collapse hides the sidebar at 1000");
    assert!(has_key(&rt, "header-expand-sidebar"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("header-expand-sidebar") && e.focused), "focus returns to the header's expand button");
    assert!(rt.state.prefs.flag("sidebarCollapsed"), "a manual hide is saved");
}

#[test]
fn sidebar_toggle_animates_in_layout_and_keeps_the_chat_aligned() {
    let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), 1280.0, 800.0);
    frame(&mut rt, 3);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(292.0));
    assert_eq!(rect(&rt, "centre").map(|r| r[0]), Some(292.0));

    rt.click_by_role("button", "Collapse sidebar");
    rt.frame(1.0 / 60.0);
    let mut widths = vec![rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]];
    let mut worst_gap = 0.0f32;
    for _ in 0..7 {
        rt.frame(1.0 / 60.0);
        let frame = rect(&rt, "sidebar-frame").expect("sidebar frame persists");
        let centre = rect(&rt, "centre").expect("centre persists");
        widths.push(frame[2]);
        worst_gap = worst_gap.max((centre[0] - (frame[0] + frame[2])).abs());
    }
    assert!(widths.windows(2).any(|w| w[1] < w[0] - 1.0), "the column shrinks across frames: {widths:?}");
    assert!(widths.iter().all(|w| *w > 44.0 && *w <= 292.0), "mid-flight widths stay in range: {widths:?}");
    assert!(worst_gap <= 1.0, "the chat stays beside the animating column: worst gap {worst_gap} px");
    age_sidebar_anim(&mut rt);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(44.0));
    assert!(has_key(&rt, "sidebar-rail"), "the rail takes over once the column settles");
    assert!(!has_key(&rt, "sidebar-resizer"));

    rt.click_by_role("button", "Expand sidebar");
    rt.frame(1.0 / 60.0);
    let mut widths = vec![rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]];
    let mut worst_gap = 0.0f32;
    for _ in 0..7 {
        rt.frame(1.0 / 60.0);
        let frame = rect(&rt, "sidebar-frame").expect("sidebar frame persists");
        let centre = rect(&rt, "centre").expect("centre persists");
        widths.push(frame[2]);
        worst_gap = worst_gap.max((centre[0] - (frame[0] + frame[2])).abs());
    }
    assert!(widths.windows(2).any(|w| w[1] > w[0] + 1.0), "the column grows across frames: {widths:?}");
    assert!(widths.iter().all(|w| *w >= 44.0 && *w < 292.0), "mid-flight widths stay in range: {widths:?}");
    assert!(worst_gap <= 1.0, "the chat stays beside the animating column: worst gap {worst_gap} px");
    age_sidebar_anim(&mut rt);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(292.0));
    assert!(has_key(&rt, "sidebar-resizer"));
    assert!(!has_key(&rt, "sidebar-rail"));
}

#[test]
fn a_collapse_cut_short_by_a_phone_width_still_ends_on_the_rail() {
    let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), 1280.0, 800.0);
    frame(&mut rt, 3);
    rt.click_by_role("button", "Collapse sidebar");
    rt.frame(1.0 / 60.0);
    rt.set_viewport((700.0, 800.0), 1.0);
    age_sidebar_anim(&mut rt);
    rt.set_viewport((1280.0, 800.0), 1.0);
    age_sidebar_anim(&mut rt);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(44.0));
    assert!(has_key(&rt, "sidebar-rail"), "the rail, with its expand button, is back");
}

#[test]
fn ctrl_b_toggles_the_sidebar_and_redraws_through_the_animation() {
    let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), 1280.0, 800.0);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::on_key);
    frame(&mut rt, 3);
    let ctrl_b = || KeyEvent { key: Key::Command('b'), mods: Mods { ctrl: true, cmd: true, ..Mods::default() } };

    rt.key(ctrl_b());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.sidebar_collapsed, "Ctrl+B collapses");
    let mut widths = vec![rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]];
    for _ in 0..7 {
        rt.frame(1.0 / 60.0);
        widths.push(rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]);
    }
    assert!(widths.windows(2).any(|w| w[1] < w[0] - 1.0), "Ctrl+B animates instead of freezing: {widths:?}");
    assert!(widths.last().is_some_and(|w| *w > 44.0 && *w < 292.0), "mid-flight after 8 frames: {widths:?}");
    age_sidebar_anim(&mut rt);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(44.0));
    assert!(has_key(&rt, "sidebar-rail"));

    rt.key(ctrl_b());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.sidebar_collapsed, "Ctrl+B expands");
    let mut widths = vec![rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]];
    for _ in 0..7 {
        rt.frame(1.0 / 60.0);
        widths.push(rect(&rt, "sidebar-frame").expect("sidebar frame persists")[2]);
    }
    assert!(widths.windows(2).any(|w| w[1] > w[0] + 1.0), "Ctrl+B expands across frames: {widths:?}");
    age_sidebar_anim(&mut rt);
    assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(292.0));
    assert!(has_key(&rt, "sidebar-resizer"));
}

#[test]
fn reduced_motion_lands_the_sidebar_toggle_at_once() {
    for (label, app_reduced, system_reduced) in [("app", true, false), ("system", false, true)] {
        let mut s = sidebar_state(prefs::Prefs::memory());
        s.reduced = app_reduced;
        let mut rt = runtime(s, 1280.0, 800.0);
        if system_reduced { rt.set_system_reduced_motion(true); }
        frame(&mut rt, 3);

        rt.click_by_role("button", "Collapse sidebar");
        rt.frame(1.0 / 60.0);
        assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(44.0), "{label}: collapse lands at once");
        assert!(has_key(&rt, "sidebar-rail"), "{label}: the rail shows at once");
        assert!(!has_key(&rt, "sidebar-resizer"), "{label}: no drag handle at rail width");

        rt.click_by_role("button", "Expand sidebar");
        rt.frame(1.0 / 60.0);
        assert_eq!(rect(&rt, "sidebar-frame").map(|r| r[2]), Some(292.0), "{label}: expand lands at once");
        assert!(has_key(&rt, "sidebar-resizer"), "{label}: the full sidebar shows at once");
        assert!(!has_key(&rt, "sidebar-rail"), "{label}: the rail is gone");
    }
}

#[test]
fn sidebar_drag_persists_per_device_and_keyboard_resets() {
    let folder = std::env::temp_dir().join(format!("awui-layout-rail-sidebar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let path = folder.join("prefs.json");
    let mut rt = runtime(sidebar_state(prefs::Prefs::at(path.clone())), 1280.0, 800.0);
    frame(&mut rt, 3);
    let at = rect(&rt, "sidebar-resizer").expect("sidebar resizer mounted");
    assert_eq!(at[2], 8.0);
    drag_handle(&mut rt, at, 58.0, false);
    assert_eq!(rect(&rt, "sidebar-resizer").map(|r| r[0] + r[2] / 2.0), Some(350.0), "the width follows the pointer before release");
    assert!(rt.state.prefs.number("sidebarWidth").is_none(), "moving the handle does not save yet");
    rt.pointer_up(at[0] + at[2] / 2.0 + 58.0, at[1] + at[3] / 2.0);
    frame(&mut rt, 2);
    assert_eq!(rt.state.prefs.number("sidebarWidth"), Some(350.0), "release saves the width");
    assert_eq!(prefs::Prefs::at(path.clone()).number("sidebarWidth"), Some(350.0), "written to the device prefs file");

    // A rebuilt window restores the saved width from the device prefs.
    let mut rebuilt = sidebar_state(prefs::Prefs::at(path.clone()));
    rebuilt.restore_device_prefs();
    let mut rt2 = runtime(rebuilt, 1280.0, 800.0);
    frame(&mut rt2, 3);
    assert_eq!(rect(&rt2, "sidebar-resizer").map(|r| r[0] + r[2] / 2.0), Some(350.0), "saved width restored");

    // Keyboard: Home/End clamp, arrows step, Enter returns to the 292 px default (stored as unset).
    rt2.focus_by_role("separator", "Resize sidebar");
    rt2.key(key(Key::Home, false));
    frame(&mut rt2, 1);
    assert_eq!(rt2.state.prefs.number("sidebarWidth"), Some(236.0));
    rt2.key(key(Key::End, false));
    frame(&mut rt2, 1);
    assert_eq!(rt2.state.prefs.number("sidebarWidth"), Some(560.0));
    rt2.key(key(Key::Left, false));
    frame(&mut rt2, 1);
    assert_eq!(rt2.state.prefs.number("sidebarWidth"), Some(544.0));
    rt2.key(key(Key::Right, true));
    frame(&mut rt2, 1);
    assert_eq!(rt2.state.prefs.number("sidebarWidth"), Some(560.0));
    rt2.key(key(Key::Enter, false));
    frame(&mut rt2, 1);
    assert_eq!(rt2.state.prefs.number("sidebarWidth"), None);
    assert_eq!(rt2.state.sidebar_width, None);
    assert_eq!(prefs::Prefs::at(path.clone()).number("sidebarWidth"), None);

    // A manual collapse survives a rebuild; expanding clears the saved hide.
    rt2.click_by_role("button", "Collapse sidebar");
    age_sidebar_anim(&mut rt2);
    assert!(prefs::Prefs::at(path.clone()).flag("sidebarCollapsed"));
    let mut rebuilt = sidebar_state(prefs::Prefs::at(path.clone()));
    rebuilt.restore_device_prefs();
    let mut rt3 = runtime(rebuilt, 1280.0, 800.0);
    frame(&mut rt3, 3);
    assert!(has_key(&rt3, "sidebar-rail"), "saved manual collapse shows the rail on a wide window");
    rt3.click_by_role("button", "Expand sidebar");
    age_sidebar_anim(&mut rt3);
    assert!(has_key(&rt3, "sidebar-resizer"));
    assert!(!prefs::Prefs::at(path.clone()).flag("sidebarCollapsed"), "expanding clears the saved hide");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn phone_drawer_opens_from_the_header_and_closes_back() {
    let mut rt = runtime(sidebar_state(prefs::Prefs::memory()), 390.0, 844.0);
    frame(&mut rt, 3);
    assert!(!has_key(&rt, "sidebar-head"), "a phone starts with its drawer closed");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("drawer-open") && e.label.as_deref() == Some("Open menu") && !e.exiting), "the header keeps the menu button");
    rt.click_by_role("button", "Open menu");
    frame(&mut rt, 3);
    assert!(has_key(&rt, "sidebar-head"), "Open menu shows the drawer");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("drawer-close") && e.label.as_deref() == Some("Close menu") && !e.exiting), "the phone head offers Close menu");
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("collapse-sidebar") && !e.exiting), "no desktop collapse button on a phone");
    rt.click_by_role("button", "Close menu");
    frame(&mut rt, 3);
    assert!(!has_key(&rt, "sidebar-head"), "Close menu hides the drawer");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("drawer-open") && !e.exiting));
}

fn pane_state(prefs: prefs::Prefs, kind: &str) -> State {
    let mut s = State::new();
    s.prefs = prefs;
    s.player.no_stream = true;
    s.settings_kicked = true;
    code_ui::restore_pane_width(&s.prefs);
    match kind {
        "side" => { s.side.open = true; s.ctx_selected = false; s.file_open = None; }
        "terminal" => { s.file_open = Some(FileOpen::Terminal); s.side.open = false; s.ctx_selected = false; }
        "github" => { s.file_open = Some(FileOpen::Github); s.side.open = false; s.ctx_selected = false; }
        "document" => {
            s.file_open = Some(FileOpen::File(code_ui::FilePane::new("src/main.rs", "fn main() {}\n")));
            s.side.open = false; s.ctx_selected = false;
        }
        "context" => { s.ctx_open = true; s.ctx_selected = true; s.side.open = false; s.file_open = None; }
        other => panic!("unknown pane kind {other}"),
    }
    s
}

fn pane_label(kind: &str) -> &'static str {
    match kind {
        "side" => "Resize the chat beside",
        "terminal" => "Resize the terminal",
        "github" => "Resize the GitHub panel",
        "document" => "Resize the document",
        "context" => "Resize the context panel",
        _ => unreachable!(),
    }
}

#[test]
fn every_pane_beside_the_chat_has_a_keyboard_handle_on_its_inner_edge() {
    for kind in ["side", "terminal", "github", "document", "context"] {
        let mut rt = runtime(pane_state(prefs::Prefs::memory(), kind), 1280.0, 800.0);
        frame(&mut rt, 3);
        let label = pane_label(kind);
        let handle = separator(&rt, label).unwrap_or_else(|| panic!("{kind} resize handle mounted"));
        assert_eq!(handle[2], 8.0, "{kind} handle is 8 px wide");
        let pane_key = crate::code_ui::slot_key(kind);
        let pane = rect(&rt, &pane_key).unwrap_or_else(|| panic!("{kind} pane mounted"));
        let inset = if kind == "context" { 12.0 } else { 0.0 };
        assert!((handle[0] - pane[0] - inset + if kind == "context" { 6.0 } else { 0.0 }).abs() <= 1.0, "{kind} handle sits on the pane's left edge: handle {handle:?}, pane {pane:?}");
        assert!(handle[1] >= pane[1] + inset - 1.0 && handle[3] >= pane[3] - 2.0 * inset - 1.0, "{kind} handle spans the pane's height");

        let before = code_ui::pane_width_kind(kind);
        rt.focus_by_role("separator", label);
        rt.key(key(Key::Left, false));
        frame(&mut rt, 2);
        let after = code_ui::pane_width_kind(kind);
        assert_eq!(after, before + 16.0, "{kind} ArrowLeft widens by 16 px");
        assert_eq!(rt.state.prefs.value("paneWidths").get(kind).and_then(|w| w.as_f64()), Some(after as f64), "{kind} key saves its width");
        rt.key(key(Key::Enter, false));
        frame(&mut rt, 2);
        assert_eq!(rt.state.prefs.value("paneWidths").get(kind).and_then(|w| w.as_f64()), None, "{kind} Enter resets to the stylesheet default");
        assert_eq!(code_ui::pane_width_kind(kind), before, "{kind} returns to default width");
    }
}

#[test]
fn dragging_the_terminal_handle_keeps_360px_for_the_chat_and_persists_once_released() {
    let folder = std::env::temp_dir().join(format!("awui-layout-rail-pane-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let path = folder.join("prefs.json");
    let mut rt = runtime(pane_state(prefs::Prefs::at(path.clone()), "terminal"), 1280.0, 800.0);
    frame(&mut rt, 4);
    let handle = separator(&rt, "Resize the terminal").expect("terminal handle");
    let start = code_ui::pane_width_kind("terminal");
    assert_eq!(start, 420.0);
    assert_eq!(rect(&rt, "centre").map(|r| r[2]), Some(568.0), "1280 - 292 sidebar - 420 terminal");

    // Widening left by 56 updates the drawn pane before release but saves nothing yet.
    drag_handle(&mut rt, handle, -56.0, false);
    assert_eq!(code_ui::pane_width_kind("terminal"), 476.0);
    assert_eq!(rect(&rt, "file-slot-terminal").map(|r| r[2]), Some(476.0), "the pane width follows the pointer");
    assert_eq!(rt.state.prefs.number("paneWidth.terminal"), None, "a held drag does not save");
    assert_eq!(prefs::Prefs::at(path.clone()).number("paneWidth.terminal"), None);
    rt.pointer_up(handle[0] + handle[2] / 2.0 - 56.0, handle[1] + handle[3] / 2.0);
    frame(&mut rt, 2);
    assert_eq!(rt.state.prefs.value("paneWidths").get("terminal").and_then(|w| w.as_f64()), Some(476.0));
    assert_eq!(prefs::Prefs::at(path.clone()).value("paneWidths").get("terminal").and_then(|w| w.as_f64()), Some(476.0));

    // Dragging far left stops at the chat's 360 px floor: 1280 - 292 - 360 = 628.
    let handle = separator(&rt, "Resize the terminal").unwrap();
    drag_handle(&mut rt, handle, -1_000.0, true);
    assert_eq!(code_ui::pane_width_kind("terminal"), 628.0);
    assert_eq!(rect(&rt, "file-slot-terminal").map(|r| r[2]), Some(628.0));
    assert_eq!(rect(&rt, "centre").map(|r| r[2]), Some(360.0), "the chat keeps its 360 px floor");
    assert_eq!(prefs::Prefs::at(path.clone()).value("paneWidths").get("terminal").and_then(|w| w.as_f64()), Some(628.0));

    // A rebuilt window restores the saved pane width.
    let mut rebuilt = State::new();
    rebuilt.prefs = prefs::Prefs::at(path.clone());
    rebuilt.player.no_stream = true;
    rebuilt.settings_kicked = true;
    rebuilt.file_open = Some(FileOpen::Terminal);
    rebuilt.restore_device_prefs();
    assert_eq!(code_ui::pane_width_kind("terminal"), 628.0);
    let mut rt2 = runtime(rebuilt, 1280.0, 800.0);
    frame(&mut rt2, 4);
    assert_eq!(rect(&rt2, "file-slot-terminal").map(|r| r[2]), Some(628.0), "saved pane width drawn after rebuild");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn an_upstream_without_tracking_never_loses_its_push_action_to_text_overlap() {
    let mut s = pane_state(prefs::Prefs::memory(), "github");
    let (status, view) = crate::github_ui::sample();
    let status = awui_api::GithubStatus { upstream: None, ..status };
    s.github.status = Some(status);
    s.github.view = Some(view);
    let mut rt = runtime(s, 1280.0, 800.0);
    frame(&mut rt, 4);
    let elements = rt.elements();
    let text = elements.iter().find(|e| e.text.as_deref() == Some("not pushed yet")).expect("the upstream fact");
    let button = rect(&rt, "github-push").expect("the Push action");
    assert!(text.rect[0] + text.rect[2] + 8.0 <= button[0] || text.rect[1] + text.rect[3] + 4.0 <= button[1],
        "the label and action must not overlap: meta {:?}, action {:?}", text.rect, button);
}

#[test]
fn active_work_drags_and_clamps_to_its_own_cap() {
    let mut rt = runtime(pane_state(prefs::Prefs::memory(), "context"), 1280.0, 800.0);
    frame(&mut rt, 4);
    let handle = separator(&rt, "Resize the context panel").expect("Active work handle");
    assert_eq!(code_ui::pane_width_kind("context"), 256.0, "clamp(240px, 20vw, 280px) at 1280");
    assert_eq!(rect(&rt, "context-panel").map(|r| r[2]), Some(256.0), "the rounded face owns the same border-box width as the web");
    assert_eq!(rect(&rt, "context-dock-slot").map(|r| r[2]), Some(280.0), "its outer slot reserves only the two shared gutters");
    drag_handle(&mut rt, handle, -32.0, true);
    assert_eq!(code_ui::pane_width_kind("context"), 288.0);
    assert_eq!(rt.state.prefs.value("paneWidths").get("context").and_then(|w| w.as_f64()), Some(288.0));
    let handle = separator(&rt, "Resize the context panel").unwrap();
    drag_handle(&mut rt, handle, -1_000.0, true);
    assert_eq!(code_ui::pane_width_kind("context"), 560.0, "Active work caps at 560 px");
    assert_eq!(rect(&rt, "centre").map(|r| r[2]).is_some_and(|w| w >= 360.0), true);
}
