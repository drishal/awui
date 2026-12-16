//! Asking another harness about one turn (`SecondOpinionDialog` on the web): which harness,
//! and what to ask. The sheet only collects the two answers; the server creates the chat that
//! answers and the record the card under the answer repeats. The reply's opening words and the
//! from → to route draw from that record in `chat_ui::answer`, never from a transcript copy.

use rune::{El, TextEdit, col, text};
use rune_kit::TextInput;

use crate::theme;
use crate::State;

/// The ask sheet's collected state: the turn, the harness picked to ask, and the question.
pub(crate) struct OpinionAsk {
    pub turn: u64,
    pub harness: String,
    pub text: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
}

impl OpinionAsk {
    pub(crate) fn new(s: &State, turn: u64) -> OpinionAsk {
        OpinionAsk { turn, harness: others(s).first().map(|h| h.id.clone()).unwrap_or_default(), text: TextEdit::new(""), busy: false, error: None }
    }
}

/// The harnesses the sheet offers: enabled, available, and not the one that produced the turn.
fn others(s: &State) -> Vec<awui_api::HarnessStatus> {
    let from = own_harness(s);
    s.harnesses.iter().filter(|h| h.enabled != Some(false) && h.available && h.id != from).cloned().collect()
}

/// The harness that produced the turn, from the chat's own snapshot words.
pub(crate) fn own_harness(s: &State) -> String {
    s.session.as_ref().and_then(|session| session.value.get("harnessId")).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

/// A harness id as its display name; the id itself where the list does not know it.
pub(crate) fn harness_name(s: &State, id: &str) -> String {
    s.harnesses.iter().find(|h| h.id == id).map_or_else(|| id.to_string(), |h| h.display_name.clone())
}

/// Whether the reply menu offers Second opinion: the web offers it where the chat can hand off
/// or another harness stands ready to ask (`App.tsx` `onOpinion`).
pub(crate) fn offered(s: &State) -> bool {
    s.session.as_ref().is_some_and(|session| session.capability("supportsHandoff")) || !others(s).is_empty()
}

impl State {
    /// Send the ask: another harness gets the turn as an ordinary chat's first prompt.
    pub(crate) fn ask_opinion(&mut self) {
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let chat = session.chat_id.clone();
        let Some(ask) = &mut self.opinion_ask else { return };
        if ask.busy || ask.harness.is_empty() { return; }
        let (turn, harness, question) = (ask.turn, ask.harness.clone(), ask.text.text.trim().to_string());
        ask.busy = true;
        ask.error = None;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.ask_second_opinion(&chat, turn, &harness, &question).map_err(|e| e.to_string()));
            let _ = out.send(crate::r2::Reply::OpinionAsk(result));
        });
    }
}

fn close(s: &mut State) {
    s.opinion_ask = None;
}

/// The ask sheet (`SecondOpinionDialog`): the route in words, the harness choices, the question.
pub(crate) fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let ask = s.opinion_ask.as_ref()?;
    let t = &s.theme;
    let offered = others(s);
    let mut body = col().key("second-opinion-form").w_full().px(18.0).pb(18.0).gap(10.0)
        .child(text("The turn goes to another harness as the first prompt of an ordinary chat in this project, which opens beside this one. It reviews and changes nothing.").font(theme::small()).color(t.muted).wrap());
    if offered.is_empty() {
        body = body.child(crate::dialog::choice(s, "opinion-harness-none".to_string(), "No other harness is available", "", true, true, |_| {}));
    } else {
        for harness in &offered {
            let id = harness.id.clone();
            let selected = ask.harness == harness.id;
            body = body.child(crate::dialog::choice(s, format!("opinion-harness-{}", harness.id), harness.display_name.as_str(), "", selected, ask.busy, move |s: &mut State| {
                if let Some(ask) = &mut s.opinion_ask { ask.harness = id.clone(); }
            }));
        }
    }
    body = body.child(
        TextInput::new(&ask.text).label("What to ask").placeholder("Leave empty for what it gets right, what it misses, and what it would do differently.").width(None)
            .on_edit(|s: &mut State| &mut s.opinion_ask.as_mut().expect("the sheet is open").text)
            .on_submit(|s: &mut State, _tx| s.ask_opinion()).build(&s.kit).key("opinion-ask-input"),
    );
    if let Some(error) = &ask.error {
        body = body.child(text(error.clone()).key("opinion-error").font(theme::small()).color(t.danger).wrap());
    }
    let busy = ask.busy;
    body = body.child(crate::dialog::foot(s, close, if busy { "Asking…".into() } else { "Ask".into() }, !busy && !offered.is_empty(), crate::State::ask_opinion));
    Some(crate::dialog::web_shell(s, "second-opinion", &format!("Second opinion · turn {}", ask.turn), 480.0, window, close, body))
}
