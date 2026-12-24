//! The transcript's usage-limit offer (`Conversation.tsx` `FallbackCard`). The approval card's
//! 16 px panel, 12 px inset, 38 px decision buttons and warning strip carry over unchanged.
//! The request runs off the UI thread; only its own error line and busy state change locally.
//! The server's cleared `fallback` field and streaming chat make the card ordinary again.

use rune::{El, Transition, col, el, row, text};

use awui_view::model::Notice;
use crate::State;
use crate::chat_ui::{Size, Tone, button_sized};
use crate::theme;
use crate::ui::{icon, icons};

/// The only offer being answered. A second press cannot race another POST.
#[derive(Debug)]
pub struct FallbackState {
    pub chat_id: Option<String>,
    pub busy: Option<String>,
    pub error: Option<String>,
    pub rx: Option<std::sync::mpsc::Receiver<Result<awui_client::FallbackAnswer, String>>>,
}

impl Default for FallbackState {
    fn default() -> Self { Self { chat_id: None, busy: None, error: None, rx: None } }
}

/// Continue with the offered target, or let the server wake this chat at its known reset.
pub fn answer(s: &mut State, notice: &Notice, action: &'static str) {
    if s.fallback.busy.is_some() { return; }
    let Some(session) = s.session.as_ref() else { return };
    let (client, chat_id) = session.action_client();
    let item_id = notice.id.clone();
    s.fallback.busy = Some(item_id.clone());
    s.fallback.error = None;
    s.fallback.chat_id = Some(chat_id.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    s.fallback.rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(client.fallback(&chat_id, &item_id, action).map_err(|error| error.to_string())); });
}

/// Apply a reply only to the chat that asked; an old chat's handoff never navigates a new one.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = s.fallback.rx.as_ref() else { return false };
    match rx.try_recv() {
        Ok(result) => {
            s.fallback.rx = None;
            s.fallback.busy = None;
            let result = if s.session.as_ref().is_some_and(|session| Some(&session.chat_id) == s.fallback.chat_id.as_ref()) { result } else { return true };
            match result {
                Ok(answer) => {
                    s.fallback.error = None;
                    if let Some(chat_id) = answer.chat_id { s.open_work_chat(&chat_id); }
                }
                Err(error) => s.fallback.error = Some(error),
            }
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => { tx.wake_after(std::time::Duration::from_millis(16)); false }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.fallback.rx = None;
            s.fallback.busy = None;
            s.fallback.error = Some("The fallback answer was cancelled.".into());
            true
        }
    }
}

/// The offer card. `in_fold` is unused deliberately: this card has its own full-width panel inset,
/// unlike the plain notice rows that can stand inside a process fold.
pub fn card(s: &State, notice: &Notice) -> El {
    let th = &s.theme;
    let Some(model) = awui_view::fallback::card(notice, s.wall_now()) else { return el().key(format!("fallback-cleared-{}", notice.id)) };
    let busy = s.fallback.busy.is_some();
    let can_wait = model.can_wait && !busy;
    let item_id = notice.clone();
    let wait_id = notice.clone();
    let continue_label = format!("Continue with {}", model.target);
    let mut actions = row().key("fallback-actions").w_full().gap(8.0).center_y().flex_wrap()
        .child(button_sized(th, "fallback-wait", "Wait until reset", Tone::Outline, Size::Decision, move |st: &mut State| answer(st, &wait_id, "wait")).disabled(!can_wait).opacity(if can_wait { 1.0 } else { 0.5 }));
    actions = actions.child(el().grow(1.0)).child(button_sized(th, "fallback-handoff", &continue_label, Tone::Contrast, Size::Decision, move |st: &mut State| answer(st, &item_id, "handoff")).disabled(busy).opacity(if busy { 0.5 } else { 1.0 }));
    let card = col()
        .key(format!("fallback-{}", notice.id))
        .role("group")
        .label("Usage limit reached")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(16.0)
        .fill(th.card())
        .border(1.0, th.hairline())
        .transition(if s.reduced_motion() { Transition::none() } else { Transition::offset(0.0, -8.0).combined(Transition::opacity()) })
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(row().key("fallback-strip").gap(8.0).center_y().child(icon("warning", icons::WARNING, 14.0, th.warn)).child(text("Usage limit reached").font(theme::small()).color(th.warn)))
        .children(model.message.map(|message| text(message).key("fallback-no-reset").font(theme::small()).color(th.muted).wrap()))
        .children((!busy).then_some(()).and_then(|_| s.fallback.error.clone()).map(|error| text(error).key("fallback-error").role("alert").font(theme::small()).color(th.danger).wrap()))
        .child(actions);
    card
}

/// A recorded offer in the transcript, for the visual proof and the runtime button tests.
pub fn scene(s: &mut State, light: bool) {
    use serde_json::json;
    let resets_at = (s.wall_now() + 3_600_000.0) as i64;
    let session_value = json!({
        "chatId": "chat-fallback", "sessionId": "fake:fallback", "harnessId": "fake", "status": "idle", "title": "Continue past the limit",
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"},
        "config": {"model": null, "thinkingLevel": null, "models": [], "thinkingLevels": []}, "capabilities": {},
        "items": [
            {"kind":"user", "id":"u1", "text":"Continue with a different model when this one reaches its limit.", "at":1000u64},
            {"kind":"assistant", "id":"ans-u1", "text":"The current model has reached its usage limit.", "thinking":"", "streaming":false, "at":1100u64, "endedAt":1200u64},
            {"kind":"notice", "id":"fallback:ans-u1", "level":"info", "text":"Usage limit reached", "ambient":true, "fallback":{"target":"Claude · acme/sonnet", "resetsAt":resets_at}}
        ]
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-fallback", session_value));
    s.apply_session();
    s.set_scheme(light);
}
