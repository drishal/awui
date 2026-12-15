//! Geometry and behaviour proof for the two icon fixes the rendered PNGs caught: ACP agents' toggle
//! dropped its plus icon while the form is open, and Invitations' Create pill drew its plus in the
//! button's contrast ink so the slot is no longer empty.
use rune::Runtime;

use crate::{State, settings_ui};

fn runtime(mut s: State, width: f32, height: f32) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    let mut rt = Runtime::new(s, crate::view, (width, height), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.6
        && inner[1] >= outer[1] - 0.6
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.6
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.6
}

fn open_section(key: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("showcase");
    s.settings.open = true;
    s.settings.section = settings_ui::section_at(key);
    s.settings.draft = Some(settings_ui::sample_draft());
    s.settings.reseed();
    s
}

#[test]
fn acp_toggle_shows_the_plus_only_while_closed() {
    let mut s = open_section("acp");
    s.settings.acp.registry = Some(crate::settings_acp_registry());
    let mut rt = runtime(s, 1280.0, 800.0);
    let elements = rt.elements();
    let closed = elements.iter().find(|e| e.key.as_deref() == Some("acp-add")).expect("closed toggle");
    assert_eq!(closed.label.as_deref(), Some("Add an ACP agent"));
    assert!(elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("plus") && e.path.starts_with(&format!("{}/", closed.path))), "the closed toggle carries the plus icon");
    rt.click("acp-add");
    rt.frame(0.0);
    let elements = rt.elements();
    let open = elements.iter().find(|e| e.key.as_deref() == Some("acp-add")).expect("open toggle");
    assert_eq!(open.label.as_deref(), Some("Close the form"));
    assert_eq!(open.expanded, Some(true));
    assert!(!elements.iter().any(|e| !e.exiting && e.key.as_deref() == Some("plus") && e.path.starts_with(&format!("{}/", open.path))), "the close toggle has no plus icon");
}

#[test]
fn invite_create_pill_keeps_its_icon_and_symmetric_insets() {
    let mut s = open_section("invites");
    s.invitations.loaded = true;
    s.invitations.name = rune::TextEdit::new("Studio phone");
    s.invitations.list = Some(awui_api::invite::InvitesReply {
        invites: vec![],
        all: crate::invitations_ui::GRANT_LABEL.iter().map(|(id, _)| (*id).to_string()).collect(),
    });
    let rt = runtime(s, 1280.0, 800.0);
    let elements = rt.elements();
    let button = elements.iter().find(|e| e.key.as_deref() == Some("invite-create")).expect("Create pill");
    let icon = elements.iter().find(|e| e.key.as_deref() == Some("create-plus") && e.path.starts_with(&format!("{}/", button.path))).expect("Create icon is drawn inside its button");
    let label = elements.iter().find(|e| e.key.as_deref() == Some("label") && e.text.as_deref() == Some("Create") && e.path.starts_with(&format!("{}/", button.path))).expect("Create label");
    assert!(icon.rect[2] > 0.0 && icon.rect[3] > 0.0, "the icon has a live slot: {:?}", icon.rect);
    assert!(inside(icon.rect, button.rect));
    assert!(inside(label.rect, button.rect));
    let left = icon.rect[0] - button.rect[0];
    let right = button.rect[0] + button.rect[2] - (label.rect[0] + label.rect[2]);
    assert!((left - right).abs() <= 1.0, "Create content keeps symmetric padding: left {left}, right {right}");
    let label_centre = label.rect[1] + label.rect[3] / 2.0;
    let button_centre = button.rect[1] + button.rect[3] / 2.0;
    assert!((label_centre - button_centre).abs() <= 1.0, "Create label is centred vertically: {label_centre} vs {button_centre}");
}
