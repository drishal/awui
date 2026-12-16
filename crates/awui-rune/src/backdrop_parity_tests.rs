//! Runtime proofs for P03: modal scrims take the web's dim and overlay blur (on the dim layer `dialog::modal`
//! mounts under each dialog, the web's `::backdrop`), and dialog
//! cards carry the --shadow-float pair and hairline edge.

use rune::Runtime;

use crate::State;

fn rendered(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    for _ in 0..2 { rt.frame(0.0); }
    rt
}

fn base() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s
}

fn scrim(rt: &Runtime<State>, key: &str) -> (f32, f32) {
    let e = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"));
    (e.fill.a, e.backdrop_blur)
}

fn check_float_shadow(rt: &Runtime<State>, key: &str, near: f32, far: f32) {
    let pose = rt.presented_pose(key).unwrap_or_else(|| panic!("{key} pose"));
    let shadows: Vec<_> = pose.shadows().iter().filter(|s| !s.inset).collect();
    assert!(shadows.iter().any(|s| s.y == 2.0 && s.blur == 6.0 && (s.color.a - near).abs() < 1e-6), "{key} near float shadow: {shadows:?}");
    assert!(shadows.iter().any(|s| s.y == 16.0 && s.blur == 40.0 && (s.color.a - far).abs() < 1e-6), "{key} far float shadow: {shadows:?}");
}

#[test]
fn shared_and_independent_dialog_scrims_are_40_percent_with_six_px_blur() {
    let mut s = base();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/longlog.json")));
    if let Some(process) = &s.turns[0].process { let id = process.id.clone(); s.open.insert(format!("proc-{id}")); }
    s.open.insert("call-fake-long-1".into());
    s.output_full = Some("fake-long-1".into());
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "output-full-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "shared shell scrim 40% + 6 px blur: {a}, {blur}");
    check_float_shadow(&rt, "output-full-room", 0.4, 0.56);
    let room = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("output-full-room")).unwrap();
    assert_eq!(room.border_color, Some(crate::theme::Theme::dark().hairline()), "shared dialog edge is the hairline");

    let mut s = base();
    s.settings.open = true;
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "settings-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "settings scrim 40% + 6 px: {a}, {blur}");
    check_float_shadow(&rt, "settings-room", 0.4, 0.56);

    let mut s = base();
    crate::shortcuts_ui::open(&mut s);
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "shortcuts-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "shortcuts scrim 40% + 6 px: {a}, {blur}");

    let mut s = base();
    crate::routines_ui::open(&mut s);
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "routines-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "routines scrim 40% + 6 px: {a}, {blur}");

    let mut s = base();
    s.open_usage();
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "usage-dialog-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "usage scrim 40% + 6 px: {a}, {blur}");
    check_float_shadow(&rt, "usage-dialog-room", 0.4, 0.56);

    let mut s = base();
    crate::dashboard_ui::open(&mut s);
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "dashboard-dim");
    assert!((a - 0.40).abs() < 1e-6 && (blur - 6.0).abs() < 1e-6, "dashboard scrim 40% + 6 px: {a}, {blur}");
    check_float_shadow(&rt, "dashboard-room", 0.4, 0.56);
}

#[test]
fn palette_keeps_its_30_percent_dim_and_adds_the_overlay_blur() {
    let mut s = base();
    crate::palette_ui::open(&mut s);
    let rt = rendered(s);
    let (a, blur) = scrim(&rt, "palette-dim");
    assert!((a - 0.30).abs() < 1e-4 && (blur - 6.0).abs() < 1e-6, "palette scrim 30% + 6 px: {a}, {blur}");
}

#[test]
fn light_float_shadows_use_the_light_strength() {
    let mut s = base();
    s.theme = crate::theme::Theme::light();
    s.kit = crate::kit_for(&s.theme);
    crate::shortcuts_ui::open(&mut s);
    let rt = rendered(s);
    check_float_shadow(&rt, "shortcuts-room", 0.2, 0.28);
}
