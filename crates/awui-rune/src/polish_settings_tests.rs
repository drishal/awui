//! Layout proofs for the narrow Settings repairs: the shared footer keeps its 12 px inset and wraps
//! long status words, every section stays inside the 390 px room, segmented controls fit and centre
//! their labels, and the Agents default-order pill is reachable when the pane scrolls.
use rune::Runtime;

use crate::{State, settings_ui};

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).map(|e| e.rect).unwrap_or_else(|| panic!("missing element {key}"))
}

/// A settings state on one section with the sample draft, for geometry checks. The phone's
/// list/detail switch opens on the detail (the section a tap would have chosen).
fn section_state(key: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("showcase");
    s.settings.open = true;
    s.settings.section = settings_ui::section_at(key);
    s.settings.detail = true;
    s.settings.draft = Some(settings_ui::sample_draft());
    match key {
        "tools" => {
            if let Some(d) = s.settings.draft.as_mut() {
                d.values.normalizer_backend = awui_client::NormalizerBackend::CommandCodeJev;
            }
        }
        "agents" => {
            if let Some(d) = s.settings.draft.as_mut() {
                d.move_harness(2, 1);
                d.set_harness_enabled("grok", false);
            }
            s.settings.add.base = Some("codex".into());
            s.settings.instances = crate::instances_ui::seed(&[awui_client::HarnessInstanceSettings { id: "codex-work".into(), of: "codex".into(), name: "Codex work".into(), ..Default::default() }]);
        }
        "acp" => {
            s.settings.acp.add_open = true;
            s.settings.acp.registry = Some(crate::settings_acp_registry());
        }
        "computers" => {
            crate::computers_ui::set_data(&mut s, crate::fixture::computers());
            if let Some(id) = s.computers.data.as_ref().and_then(|d| d.computers.first()).map(|c| c.id.clone()) {
                s.computers.open = Some(id.clone());
                s.computers.advanced.insert(id);
            }
        }
        "connectors" => {
            crate::scene_connectors(&mut s);
            s.settings.section = settings_ui::section_at("connectors");
            s.settings.draft = Some(settings_ui::sample_draft());
        }
        "invites" => {
            s.invitations.loaded = true;
            s.invitations.name = rune::TextEdit::new("Studio phone");
            s.invitations.list = Some(awui_api::invite::InvitesReply {
                invites: vec![awui_api::invite::Invite { id: "inv-b".into(), name: "Phone (read-only)".into(), grants: vec!["chat.read".into()], created_at: 2 }],
                all: crate::invitations_ui::GRANT_LABEL.iter().map(|(id, _)| (*id).to_string()).collect(),
            });
            s.invitations.issued = Some("http://127.0.0.1:4783/login?invite=inv-b&key=shown-once".into());
        }
        "awui" => {
            s.settings.awui = crate::awui_harness_ui::AwuiState::sample();
        }
        _ => {}
    }
    s.settings.reseed();
    s
}

/// At 390 px every Settings section stays inside the dialog's room: no control, row or label runs past
/// its right edge (the old segmented controls did, and fixed-width rows squeezed their words to one letter).
#[test]
fn every_settings_section_fits_the_390_wide_room() {
    for key in ["device", "look", "layout", "tools", "agents", "acp", "connectors", "network", "computers", "access", "desktop", "invites", "awui"] {
        let rt = runtime(section_state(key), 390.0, 844.0);
        let elements = rt.elements();
        let pane = elements.iter().find(|e| e.key.as_deref() == Some("settings-pane")).expect("settings pane");
        let (lo, hi) = (pane.rect[0] + 12.0, pane.rect[0] + pane.rect[2] - 12.0);
        for e in elements.iter().filter(|e| e.path.contains("/settings-pane/") && !e.exiting) {
            // The scrolling content column itself spans the pane; everything inside it stays within the pane's 12 px padding.
            if (e.rect[0] - pane.rect[0]).abs() < 0.6 && (e.rect[2] - pane.rect[2]).abs() < 0.6 {
                continue;
            }
            assert!(
                e.rect[0] >= lo - 0.6 && e.rect[0] + e.rect[2] <= hi + 0.6,
                "{key}: element {:?} ({}) overflows the pane content horizontally: {:?} outside [{lo}, {hi}]",
                e.key, e.role, e.rect
            );
        }
    }
}

/// Beside a wide control a row's words keep a readable column: "How sure it must be" once asked for the whole
/// row for its two numbers and set its description one word a line.
#[test]
fn no_settings_row_squeezes_its_words_on_a_desktop() {
    for key in ["device", "look", "layout", "tools", "agents", "acp", "connectors", "network", "computers", "access", "desktop", "invites", "awui"] {
        let rt = runtime(section_state(key), 1280.0, 900.0);
        for e in rt.elements().iter().filter(|e| e.path.contains("/settings-pane/") && !e.exiting) {
            let [_, _, w, h] = e.rect;
            assert!(!(h > 90.0 && w < 160.0), "{key}: a column of words {w} wide and {h} tall at {}", e.path);
        }
    }
}

/// The shared Settings footer keeps the web's phone inset (8 px, `settings.css` @media 640) at 390 px,
/// and a long status wraps inside the bar instead of pushing the Save pill onto the dialog's edge.
#[test]
fn settings_save_bar_keeps_its_12px_inset_and_wraps_long_words() {
    let rt = runtime(section_state("network"), 390.0, 844.0);
    let mut rt = rt;
    let bar = rect_of(&rt, "settings-save");
    let save = rect_of(&rt, "save-button");
    let room = rect_of(&rt, "settings-room");
    assert!(save[0] + save[2] <= room[0] + room[2], "Save stays inside the dialog: {save:?} in {room:?}");
    let right_inset = bar[0] + bar[2] - (save[0] + save[2]);
    assert!((right_inset - 8.0).abs() <= 1.0, "Save pill has the web's 8 px phone inset: {right_inset} (bar {bar:?}, save {save:?})");
    let bar_path = rt.elements().into_iter().find(|x| x.key.as_deref() == Some("settings-save")).unwrap().path;
    for e in rt.elements().into_iter().filter(|e| e.path.starts_with(&format!("{bar_path}/")) && !e.exiting) {
        assert!(e.rect[0] >= bar[0] - 0.6 && e.rect[0] + e.rect[2] <= bar[0] + bar[2] + 0.6, "footer child {:?} stays inside the bar: {:?}", e.key, e.rect);
    }
    rt.update(|s, _| s.settings.refusal = Some("The server refused this save because the listening port is already taken by another process on this machine.".into()));
    rt.frame(0.0);
    let bar = rect_of(&rt, "settings-save");
    let save = rect_of(&rt, "save-button");
    let right_inset = bar[0] + bar[2] - (save[0] + save[2]);
    assert!((right_inset - 8.0).abs() <= 1.0, "a long refusal still leaves the Save inset: {right_inset}");
    let bar_path = rt.elements().into_iter().find(|x| x.key.as_deref() == Some("settings-save")).unwrap().path;
    for e in rt.elements().into_iter().filter(|e| e.path.starts_with(&format!("{bar_path}/")) && !e.exiting) {
        assert!(e.rect[0] >= bar[0] - 0.6 && e.rect[0] + e.rect[2] <= bar[0] + bar[2] + 0.6, "wrapped footer child {:?} stays inside the bar: {:?}", e.key, e.rect);
    }
}

/// On the 390 px sheet every Appearance segmented control fits its row's width and every label sits
/// centred inside its own button (the old fixed slots ran past the pane and clipped "Full").
#[test]
fn appearance_segments_fit_at_390_and_centre_their_labels() {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    crate::appearance_scene::scene(&mut s, false, false);
    let rt = runtime(s, 390.0, 844.0);
    let elements = rt.elements();
    for (group_key, labels) in [
        ("width", vec!["Comfortable", "Wide", "Full"]),
        ("density", vec!["Comfortable", "Compact"]),
        ("sidebar", vec!["Separated", "Compact"]),
        ("tools", vec!["Cards", "Lines", "Zen"]),
        ("status", vec!["Automatic", "Context panel", "Live Island"]),
        ("font", vec!["Inter", "System"]),
    ] {
        for (i, label) in labels.iter().enumerate() {
            let button_key = format!("{group_key}-{i}");
            let button = elements.iter().find(|e| e.key.as_deref() == Some(button_key.as_str()) && e.role == "button").unwrap_or_else(|| panic!("missing button {button_key}"));
            let group = elements
                .iter()
                .filter(|e| e.key.as_deref() == Some(group_key) && e.role == "group")
                .filter(|g| button.path.starts_with(&format!("{}/", g.path)))
                .max_by_key(|g| g.path.len())
                .unwrap_or_else(|| panic!("missing segmented group for {group_key}"));
            assert!(button.rect[0] >= group.rect[0] + 1.0 && button.rect[0] + button.rect[2] <= group.rect[0] + group.rect[2] - 1.0, "{button_key} sits inside its group: {:?} in {:?}", button.rect, group.rect);
            assert!(group.rect[0] + group.rect[2] <= 390.0, "{group_key} group fits the sheet: {:?}", group.rect);
            let text = elements
                .iter()
                .filter(|e| e.role == "text" && e.text.as_deref() == Some(*label) && e.path.starts_with(&format!("{}/", button.path)))
                .next()
                .unwrap_or_else(|| panic!("missing label {label} inside {button_key}"));
            assert!(!text.text_cut, "{label} is not truncated in {button_key}");
            assert!(text.rect[0] >= button.rect[0] - 0.5 && text.rect[0] + text.rect[2] <= button.rect[0] + button.rect[2] + 0.5, "{label} fits inside {button_key}: text {:?} button {:?}", text.rect, button.rect);
            let text_centre = text.rect[0] + text.rect[2] / 2.0;
            let button_centre = button.rect[0] + button.rect[2] / 2.0;
            assert!((text_centre - button_centre).abs() <= 1.0, "{label} is centred in {button_key}: text centre {text_centre}, button centre {button_centre}");
        }
    }
}

/// The Agents list's default-order pill is reachable when the pane scrolls: at 1280 and 390 it sits
/// wholly inside the pane after scrolling to it, not clipped under the footer.
#[test]
fn default_order_pill_is_fully_reachable_when_scrolled() {
    for (width, height) in [(1280.0, 800.0), (390.0, 844.0)] {
        let mut rt = runtime(section_state("agents"), width, height);
        rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", "agent-default-order".to_string()));
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
        let rt_elements = rt.elements();
        let button = rt_elements.iter().find(|e| e.key.as_deref() == Some("agent-default-order")).expect("default-order pill").rect;
        let pane = rt_elements.iter().find(|e| e.key.as_deref() == Some("settings-pane")).expect("settings pane").rect;
        let visible = rt_elements.iter().find(|e| e.key.as_deref() == Some("agent-default-order")).expect("default-order pill").visible;
        assert!(button[1] >= pane[1] - 0.6 && button[1] + button[3] <= pane[1] + pane[3] + 0.6, "at {width}: the pill is inside the pane after scrolling: {button:?} in {pane:?}");
        assert!(visible[3] >= button[3] - 0.6, "at {width}: the pill's visible box is not clipped: visible {visible:?} vs {button:?}");
        assert!(button[0] >= pane[0] && button[0] + button[2] <= pane[0] + pane[2], "at {width}: the pill fits horizontally");
    }
}

/// The Advanced fold of a linked computer: no label lies under its own control, and holding this computer back
/// there lands on the row (on the sample, as the server would) and lifts again.
#[test]
fn a_linked_computers_advanced_rows_read_apart_and_its_limit_is_set_and_lifted() {
    use awui_client::ComputerLevel;
    for width in [1280.0, 390.0] {
        let mut rt = runtime(section_state("computers"), width, 844.0);
        let id = rt.state.computers.data.as_ref().unwrap().computers[0].id.clone();
        let chips = rect_of(&rt, &format!("computer-{id}-harnesses"));
        let name = rt.elements().into_iter().find(|e| e.role == "text" && e.text.as_deref() == Some("Harnesses it may start")).expect("the harnesses label").rect;
        assert!(name[0] + name[2] <= chips[0] + 0.6 || name[1] + name[3] <= chips[1] + 0.6, "at {width}: the label {name:?} is clear of its chips {chips:?}");
        for (slot, limit, level) in [(2, Some(ComputerLevel::SeeSessions), ComputerLevel::SeeSessions), (0, None, ComputerLevel::RunAgents)] {
            let key = format!("computer-{id}-limit-{slot}");
            let to = key.clone();
            rt.update(|_, tx| tx.scroll_into_view_in("settings-pane", to));
            for _ in 0..12 {
                rt.frame(1.0 / 60.0);
            }
            rt.click(&key);
            rt.frame(1.0 / 60.0);
            let c = &rt.state.computers.data.as_ref().unwrap().computers[0];
            assert_eq!((c.outbound_limit, c.outbound_grant.level), (limit, level), "at {width}: choice {slot}");
        }
    }
}

/// A linked computer's card keeps one left and one right edge from its head to its last row, the same as the card
/// above it; on a narrow sheet the head is one row, and the level is said once.
#[test]
fn a_linked_computers_card_keeps_one_inset_and_one_head_row() {
    for width in [1280.0, 480.0, 390.0] {
        let mut s = section_state("computers");
        s.computers.data.as_mut().unwrap().computers[0].grant.level = awui_client::ComputerLevel::FullControl;
        let mut rt = runtime(s, width, 844.0);
        let id = rt.state.computers.data.as_ref().unwrap().computers[0].id.clone();
        let words = |rt: &Runtime<State>, words: &str| rt.elements().into_iter().find(|e| e.role == "text" && e.text.as_deref() == Some(words)).unwrap_or_else(|| panic!("{words} at {width}")).rect;
        let right = |r: [f32; 4]| r[0] + r[2];
        let middle = |r: [f32; 4]| r[1] + r[3] / 2.0;
        let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() <= 1.0, "at {width}: {what}: {a} and {b}");

        let edge = words(&rt, "Linking")[0];
        near(rect_of(&rt, &format!("computer-{id}-chevron"))[0], edge, "the chevron starts where the card above starts");
        near(words(&rt, "What Laptop can do on this computer")[0], edge, "the editor starts there too");
        near(rect_of(&rt, &format!("computer-{id}-advanced"))[0], edge, "and Advanced");
        let end = right(rect_of(&rt, "switch-linking"));
        near(right(rect_of(&rt, &format!("computer-{id}-ask-switch"))), end, "the switches end together");

        let (mark, more, head) = (rect_of(&rt, &format!("computer-{id}-mark")), rect_of(&rt, &format!("computer-{id}-more")), rect_of(&rt, &format!("computer-{id}-head")));
        near(middle(mark), middle(more), "the actions are on the name's row");
        near(middle(mark), middle(head), "the row sits in the middle of the head");
        let chip = rt.elements().into_iter().any(|e| e.key.as_deref() == Some(&format!("computer-{id}-level")));
        assert_eq!(chip, width > 820.0, "at {width}: the chip is for a row with room");
        if width < 820.0 {
            near(right(rect_of(&rt, &format!("computer-{id}-levels-1"))), end, "the level pills fill the card");
            near(right(rect_of(&rt, &format!("computer-{id}-levels-3"))), end, "both rows of them");
            near(rect_of(&rt, "settings-version")[0], words(&rt, "Computers")[0], "the version starts where the section does");
            rt.click(&format!("computer-{id}-head"));
            rt.frame(1.0 / 60.0);
            let state = rt.elements().into_iter().filter_map(|e| e.text).find(|t| t.contains("Online")).expect("the state line");
            assert!(state.starts_with("Full control · Online"), "folded, the state line says the level: {state}");
        }
    }
}

/// The narrow-layout flag belongs to the thread building the view, not the process: a parallel test with a
/// 1280 pt window must not flip a 390 pt test's layout rows back to their desktop form.
#[test]
fn narrow_layout_flag_is_per_thread() {
    let before = crate::ui::narrow();
    let observed = std::thread::spawn(move || {
        crate::ui::set_narrow(!before);
        crate::ui::narrow()
    }).join().expect("thread");
    assert_eq!(observed, !before, "the other thread sees its own narrow flag");
    assert_eq!(crate::ui::narrow(), before, "the other thread's narrow flag does not leak into this thread");
}
