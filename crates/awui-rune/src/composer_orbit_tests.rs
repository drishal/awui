//! Runtime proofs for Stop's working ring: the arc rotates at the shared 30 Hz, never the
//! button or glyph, and reduced/Simple motion hold one static arc. Settling freezes the ink,
//! stops the orbit clock and restores the same 40 px Send circle.

use rune::Runtime;
use crate::State;

fn runtime(working: bool, reduced: bool, simple: bool) -> Runtime<State> {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.prefs.set_flag("liquidEffects", !simple);
    s.reduced = reduced;
    s.player.no_stream = true;
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "orbit", serde_json::json!({
        "chatId":"orbit", "sessionId":"fake:orbit", "harnessId":"fake",
        "status":if working { "running" } else { "idle" }, "title":"working ring",
        "items":[], "pending":[], "capabilities":{}, "config":{},
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
    })));
    s.apply_session();
    s.working = working;
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.set_system_reduced_motion(reduced);
    // No recorded session poll: this test exercises the renderer's frame scheduler alone.
    for _ in 0..3 { rt.frame(1.0 / 30.0); }
    rt
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

/** The shared rotation track's angular sample: phase in turns mapped to radians. */
fn angle(rt: &Runtime<State>) -> f32 {
    element(rt, "stop-orbit").loop_phase.unwrap_or(0.0) as f32 * std::f32::consts::TAU
}

/** Only the arc's frame work, excluding the fixture's unrelated timers and fades. */
fn orbit_work(rt: &Runtime<State>) -> bool {
    rt.presented_pose("stop-orbit").is_some_and(|pose| pose.moving())
}

#[test]
fn the_orbit_turns_at_30hz_without_moving_stop_or_its_glyph() {
    let mut rt = runtime(true, false, false);
    let before = element(&rt, "composer-send").rect;
    let glyph = element(&rt, "stop").rect;
    let a = angle(&rt);
    assert!(a > 0.0, "orbit sampled a nonzero angle: {a}");
    for tick in 0..9 {
        let due = rt.wake_deadline().expect("a visible orbit wake");
        let dt = due - rt.clock;
        assert!((dt - 1.0 / 30.0).abs() < 0.0001 || dt == 0.0, "30 Hz tick {tick}: {dt}");
        rt.frame(dt);
    }
    let a = angle(&rt);
    let mut angles = vec![a];
    for _ in 0..8 {
        rt.frame(0.3 / 8.0);
        angles.push(angle(&rt));
        assert_eq!(element(&rt, "composer-send").rect, before);
        assert_eq!(element(&rt, "stop").rect, glyph);
        assert_eq!((glyph[2], glyph[3]), (14.0, 14.0));
    }
    assert!((rt.wake_deadline().expect("a following wake") - rt.clock - 1.0 / 30.0).abs() < 0.0001, "following 30 Hz wake");
    assert!(angles.windows(2).all(|pair| pair[1] > pair[0]), "angles");
    let increments: Vec<f32> = angles.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(increments.iter().all(|d| (*d - std::f32::consts::TAU * (0.3 / 8.0) / crate::theme::ORBIT_PERIOD as f32).abs() < 0.0001), "phase samples: {increments:?}");
}

#[test]
fn settling_fades_at_the_final_angle_without_moving_the_button() {
    let mut rt = runtime(true, false, false);
    let before = element(&rt, "composer-send").rect;
    let final_angle = angle(&rt);
    rt.update(|s, _| {
        // A server status event is how a genuine run settles (polish item 1); a recorded session's
        // unavailable network stop is not a substitute for that input.
        s.working = false;
        s.session.as_mut().unwrap().value["status"] = serde_json::json!("idle");
    });
    rt.frame(0.0);
    rt.frame(0.06);
    let (_, opacity) = rt.presented("stop-orbit").expect("arc fades on Send");
    assert!(opacity > 0.0 && opacity < 1.0, "{opacity}");
    assert_eq!(angle(&rt), final_angle);
    rt.frame(0.07);
    assert_eq!(rt.presented("stop-orbit-fade").unwrap().1, 0.0);
    rt.frame(0.3);
    assert_eq!(rt.wake_deadline(), None);
    assert_eq!(element(&rt, "composer-send").label.as_deref(), Some("Send"));
    assert_eq!(element(&rt, "composer-send").rect, before);
    assert_eq!(angle(&rt), final_angle);
}

#[test]
fn reduced_and_simple_motion_draw_a_static_arc_without_a_wake() {
    for reduced in [true, false] {
        let mut rt = runtime(true, reduced, !reduced);
        let before = angle(&rt);
        for _ in 0..8 {
            rt.frame(0.3 / 8.0);
            assert_eq!(angle(&rt), before);
        }
        assert!(!orbit_work(&rt), "reduced {reduced} static orbit needs no clock");
        assert_eq!(element(&rt, "stop").rect[2], 14.0);
    }
}

#[test]
fn hidden_unfocused_and_settled_buttons_request_no_frames() {
    // Isolate the button from the transcript's independent working indicators.
    let mut state = State::new();
    state.prefs = crate::prefs::Prefs::memory();
    state.working = true;
    let mut rt = Runtime::new(state, |s, _| {
        rune::el().on_window_focus(|s: &mut State, focused, _: &mut rune::Tx| s.window_focused = focused)
            .child(crate::composer_ui::send_button(s))
    }, (100.0, 100.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.wake_deadline().is_some());
    rt.set_live_visible(false);
    assert!(!rt.frame(0.04));
    assert_eq!(rt.wake_deadline(), None);
    rt.set_live_visible(true);
    rt.window_focus(true);
    rt.frame(0.04);
    assert!(rt.wake_deadline().is_some());
    rt.window_focus(false);
    assert!(!rt.frame(0.04));
    assert_eq!(rt.wake_deadline(), None);
    rt.window_focus(true);
    rt.frame(0.04);
    assert!(rt.wake_deadline().is_some());
    rt.update(|s, _| s.working = false);
    rt.frame(0.0);
    for _ in 0..30 { rt.frame(1.0 / 30.0); }
    assert!(!rt.frame(0.04));
    assert_eq!(rt.wake_deadline(), None);
}
