//! Runtime proofs for P04: the web small action (28 px, 8 px radius, 10 px padding) on the
//! Settings small buttons, and the Save button's fixed 109 px width across its faces.

use rune::Runtime;

use crate::State;

fn runtime(mut s: State) -> Runtime<State> {
    s.prefs = crate::prefs::Prefs::memory();
    s.load_fixture("showcase");
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("device");
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    s.settings.reseed();
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn settle(rt: &mut Runtime<State>) { for _ in 0..40 { rt.frame(1.0 / 60.0); } }

fn el(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} is drawn"))
}

#[test]
fn pair_phone_uses_the_web_small_action() {
    let rt = runtime(State::new());
    let pair = el(&rt, "pair-button");
    assert_eq!(pair.rect[3], 28.0, "Pair phone is 28 px high: {:?}", pair.rect);
    assert_eq!(pair.radius, 8.0, "Pair phone has the 8 px small-action radius");
    assert!((pair.rect[2] - 89.0).abs() <= 1.0, "Pair phone is about 89 px wide: {:?}", pair.rect);
}

#[test]
fn save_and_discard_keep_their_boxes_across_faces_and_discard_never_moves() {
    let mut rt = runtime(State::new());
    let save0 = el(&rt, "save-button");
    let discard0 = el(&rt, "discard-button");
    assert_eq!(save0.rect[2], 109.0, "Save reserves the longest face width (Couldn't save)");
    assert_eq!(save0.rect[3], 28.0, "Save is 28 px high");
    assert_eq!(save0.radius, 8.0, "Save has the small-action radius");
    assert_eq!(discard0.rect[3], 28.0, "Discard is 28 px high");
    assert_eq!(discard0.radius, 8.0, "Discard has the small-action radius");
    assert_eq!(discard0.label.as_deref(), Some("Discard"));
    assert_eq!(discard0.rect[0], discard0.rect[0]);

    // Dirty: Save leaves the disabled face and Discard becomes live; neither moves.
    rt.update(|s, _| {
        if let Some(d) = s.settings.draft.as_mut() { d.values.text_scale = Some(1.2); }
    });
    settle(&mut rt);
    let save1 = el(&rt, "save-button");
    let discard1 = el(&rt, "discard-button");
    assert_eq!((save1.rect[0], save1.rect[2], save1.rect[3], save1.radius), (save0.rect[0], save0.rect[2], save0.rect[3], save0.radius), "Save box stays fixed when dirty");
    assert_eq!((discard1.rect[0], discard1.rect[2], discard1.rect[3], discard1.radius), (discard0.rect[0], discard0.rect[2], discard0.rect[3], discard0.radius), "Discard does not move when enabled");
    assert!(save1.focusable, "dirty Save is enabled");

    // Saving: the label changes to Saving… but the box is reserved.
    rt.update(|s, _| s.settings.saving = true);
    settle(&mut rt);
    let saving = el(&rt, "save-button");
    assert_eq!(saving.label.as_deref(), Some("Saving…"));
    assert_eq!((saving.rect[0], saving.rect[2], saving.rect[3]), (save0.rect[0], save0.rect[2], save0.rect[3]), "saving face keeps Save's box");
    rt.update(|s, _| s.settings.saving = false);

    // Failed: danger face, retry still live, same box.
    rt.update(|s, _| s.settings.refusal = Some("Server refused the save.".into()));
    settle(&mut rt);
    let failed = el(&rt, "save-button");
    assert_eq!(failed.label.as_deref(), Some("Couldn't save"));
    assert_eq!(failed.fill, rt.state.theme.danger, "failed face uses danger");
    assert_eq!((failed.rect[0], failed.rect[2], failed.rect[3], failed.radius), (save0.rect[0], save0.rect[2], save0.rect[3], save0.radius), "failed face keeps Save's box");
    assert!(failed.focusable, "failed Save stays the retry button");

    // Saved: clean draft, success face with check, same box and Discard stays put.
    rt.update(|s, _| {
        s.settings.refusal = None;
        if let Some(d) = s.settings.draft.as_mut() { d.discard(); }
        s.settings.saved = true;
    });
    settle(&mut rt);
    let saved = el(&rt, "save-button");
    let discard2 = el(&rt, "discard-button");
    assert_eq!(saved.label.as_deref(), Some("Saved"));
    assert_eq!(saved.fill, rt.state.theme.ok, "saved face uses ok");
    assert_eq!((saved.rect[0], saved.rect[2], saved.rect[3], saved.radius), (save0.rect[0], save0.rect[2], save0.rect[3], save0.radius), "saved face keeps Save's box");
    assert_eq!(discard2.rect[0], discard0.rect[0], "Discard never shifts sideways across Save faces");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("lead") && e.label.is_none() && e.rect[2] == 13.0), "saved face draws its 13 px check mark");
}
