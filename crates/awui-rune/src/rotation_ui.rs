//! The web's RotationHint above the composer. Selecting it creates a fresh native session beside
//! this one; the original stream, tab and draft stay retained. Navigation, a new run or dismissal
//! invalidates the in-flight reply instead of letting it replace a different chat.
use rune::{El, GrowthSpec, Tx, Transition, col, el, row, text};
use crate::{State, theme};
use serde_json::Value;

/// The source facts and sequence are copied at press; no transcript is copied or parsed.
pub(crate) struct Rotation {
    pub serial: u64,
    pub chat_id: String,
    pub native_id: String,
    pub rx: std::sync::mpsc::Receiver<Result<Value, String>>,
}

pub(crate) fn card(s: &State) -> Option<El> {
    let hint = s.rotation_hint()?;
    let t = &s.theme;
    let start = rune_kit::Button::new("Start fresh session")
        .variant(rune_kit::ButtonVariant::Outline).control_size(rune_kit::ControlSize::Small)
        .disabled(s.rotation.is_some() || s.working)
        .help("Start a fresh session from this chat's transcript; this one stays open")
        .on_press(|s: &mut State| start(s)).build(&s.kit).key("rotation-start");
    let dismiss = rune_kit::Button::new("Don't ask again")
        .variant(rune_kit::ButtonVariant::Ghost).control_size(rune_kit::ControlSize::Small)
        .help("Stop offering this on this device")
        .on_press(|s: &mut State| {
            s.rotation = None;
            s.prefs.set_flag(awui_view::rotation::ROTATION_OFF_KEY, true);
        }).build(&s.kit).key("rotation-dismiss");
    let actions = row().gap(8.0).center_y().child(start).child(dismiss);
    // The web phone rule puts the sentence above both actions. Desktop keeps them adjacent.
    let content = if crate::ui::narrow() {
        col().w_full().gap(8.0)
            .child(text(awui_view::rotation::rotation_text(&hint)).key("rotation-text").font(theme::small()).color(t.text_2).wrap().w_full())
            .child(row().w_full().child(el().grow(1.0)).child(actions))
    } else {
        row().w_full().gap(8.0).center_y()
            .child(text(awui_view::rotation::rotation_text(&hint)).key("rotation-text").font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0))
            .child(actions)
    };
    Some(crate::composer_ui::stack_card(s, t, "rotation-hint")
        .role("status").transition(Transition::none())
        .child(col().w_full().min_h(32.0).pl(12.0).pr(12.0).py(8.0).center_y()
            .growth(GrowthSpec::default()).child(content)))
}

fn start(s: &mut State) {
    if s.rotation.is_some() || s.working || s.rotation_hint().is_none() { return; }
    let Some(session) = s.session.as_ref() else { return };
    let (client, source) = session.action_client();
    let Some(native_id) = session.value.get("sessionId").and_then(Value::as_str).map(str::to_string) else { return; };
    let serial = s.rotation_serial.wrapping_add(1);
    s.rotation_serial = serial;
    let (reply, rx) = std::sync::mpsc::channel();
    s.rotation = Some(Rotation { serial, chat_id: source.clone(), native_id, rx });
    std::thread::spawn(move || { let _ = reply.send(client.rotate(&source).map_err(|error| error.to_string())); });
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(current) = s.rotation.take() else { return false };
    let result = match current.rx.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            s.rotation = Some(current);
            tx.wake_after(std::time::Duration::from_millis(16));
            return false;
        },
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("The rotation request ended without a response".into()),
        Ok(result) => result,
    };
    let Some(session) = s.session.as_ref() else { return true; };
    let expected = current.serial == s.rotation_serial && session.chat_id == current.chat_id
        && session.value.get("sessionId").and_then(Value::as_str) == Some(current.native_id.as_str())
        && !s.working && s.rotation_hint().is_some();
    if !expected { return true; }
    let base = session.base.clone();
    match result.and_then(|reply| {
        let snapshot = reply.get("snapshot").cloned().ok_or_else(|| "The server returned no fresh chat".to_string())?;
        if snapshot.get("sessionId").and_then(Value::as_str) == Some(current.native_id.as_str()) {
            return Err("The server returned the same native session".into());
        }
        crate::session::Session::from_snapshot(&base, snapshot)
    }) {
        Ok(opened) => s.adopt_native_session(opened),
        Err(error) => s.toasts.push("rotation-failed", &format!("Could not start a fresh session: {error}"), crate::toasts::Kind::Danger, s.now),
    }
    true
}

/// A recorded chat used by the visual fixture and loopback interaction tests.
pub(crate) fn recorded(base: &str, id: &str, percent: f64) -> crate::session::Session {
    crate::session::Session::recorded(base, id, serde_json::json!({
        "chatId":id, "sessionId":format!("fake:{id}"), "harnessId":"fake", "status":"idle",
        "title":id, "items":[{"kind":"user","id":"u","text":"Carry the exact latest turn","at":1_000}],
        "pending":[], "capabilities":{"supportsHandoff":true},
        "context":{"window":200000,"percent":percent},
        "workspace":{"id":"ws","path":"/workspace/demo","name":"demo"}
    }))
}

/// A still with the offer above an unsent composer draft, not a fabricated live request.
pub(crate) fn scene(s: &mut State, light: bool) {
    s.session = Some(recorded("http://127.0.0.1:9", "rotation", 90.0));
    s.apply_session();
    s.draft.text = "The original draft remains in its tab".into();
    s.prefs.set_flag("sidebarCollapsed", true);
    s.set_scheme(light);
}
