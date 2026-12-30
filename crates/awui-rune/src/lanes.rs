//! What the person tells a chat (send, stop, answer, a model or effort change) goes out here, off the window's thread.
//! One chat's commands leave one at a time, in the order they were given, so an effort change made before a prompt is there
//! when the prompt lands. The window shows a command's effect at once and takes it back if the server refuses. A command
//! whose answer was lost on the way is asked again for up to a minute under the same Idempotency-Key, which the server
//! runs only once. The idea is t3code-rune's lanes (MIT).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use awui_client::{Client, ClientError};
use awui_view::draft_chips::ImageRefRange;
use awui_view::images::PendingImage;
use rune::{El, TextStyle, Transition, row, text};
use serde_json::Value;

use crate::composer_send::{Attempt, ParkedPaste};
use crate::{State, icons, theme, toasts, ui};

/// How long a command whose server cannot be reached is tried again.
const RECONNECT: Duration = Duration::from_secs(60);
/// A prompt says it is on its way only when that takes longer than a glance; most are accepted well before.
const SLOW: Duration = Duration::from_millis(150);

pub type Reply = Result<Value, ClientError>;

/// What the window shows of a command before the server has answered it.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    None,
    /// The chat's config with these keys.
    Config(Value),
    /// A run that is stopping.
    Stopping,
    /// A request that is no longer waiting.
    Answered(String),
}

/// A prompt that has left the composer, whole, so a refused one can go back where it was written.
#[derive(Debug, Clone)]
pub struct Sent {
    pub draft_key: String,
    pub text: String,
    pub images: Vec<PendingImage>,
    pub refs: Vec<ImageRefRange>,
    pub pastes: Vec<ParkedPaste>,
    pub attempt: Attempt,
}

type Run = Box<dyn FnMut(&Client, &str) -> Reply + Send>;
type Done = Box<dyn FnOnce(&mut State, Reply)>;

pub struct Command {
    pub key: String,
    pub effect: Effect,
    pub sent: Option<Sent>,
    pub run: Run,
    pub done: Done,
}

struct Job {
    run: Option<Run>,
    done: Done,
    effect: Effect,
    /// What the effect covers, to put back on a refusal.
    before: Value,
    sent: Option<Sent>,
    client: Client,
    given: Instant,
    started: Option<Instant>,
    answer: Option<Receiver<Reply>>,
    /// Set by the worker once an attempt has failed to reach the server.
    lost: Arc<AtomicBool>,
    /// What the dock last drew of it: whether it is slow, and whether it is being tried again.
    drawn: (bool, bool),
}

#[derive(Default)]
pub struct Lanes(BTreeMap<String, VecDeque<Job>>);

impl Lanes {
    /// Whether a prompt of this chat is still on its way: the next one waits for it, as the web's Send does.
    pub fn sending(&self, chat: &str) -> bool {
        self.0.get(chat).is_some_and(|lane| lane.iter().any(|job| job.sent.is_some()))
    }
}

/// Whether the server may never have heard this command, or could not reach the computer it is for.
fn unheard(error: &ClientError) -> bool {
    match error {
        ClientError::Transport(_) => true,
        ClientError::Http { code, .. } => matches!(code.as_str(), "computer_offline" | "link_call_timeout" | "request_in_progress"),
        ClientError::Decode(_) => false,
    }
}

fn work(mut run: Run, client: Client, chat: String, lost: Arc<AtomicBool>) -> Receiver<Reply> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (start, mut pause) = (Instant::now(), Duration::from_millis(250));
        let reply = loop {
            match run(&client, &chat) {
                Err(error) if unheard(&error) && start.elapsed() + pause < RECONNECT => {
                    lost.store(true, Ordering::Relaxed);
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_secs(4));
                }
                reply => break reply,
            }
        };
        let _ = tx.send(reply);
    });
    rx
}

/// Lay an effect over the record. What it covered is returned when the record did not already say so.
fn lay(effect: &Effect, value: &mut Value) -> Option<Value> {
    match effect {
        Effect::None => None,
        Effect::Config(patch) => {
            let config = value.get_mut("config")?.as_object_mut()?;
            let patch = patch.as_object()?;
            if patch.iter().all(|(key, wanted)| config.get(key) == Some(wanted)) { return None; }
            Some(patch.iter().map(|(key, wanted)| (key.clone(), config.insert(key.clone(), wanted.clone()).unwrap_or(Value::Null))).collect::<serde_json::Map<_, _>>().into())
        }
        Effect::Stopping => {
            let status = value.get_mut("status").filter(|status| *status == "running")?;
            Some(std::mem::replace(status, "stopping".into()))
        }
        Effect::Answered(id) => {
            let pending = value.get_mut("pending")?.as_array_mut()?;
            let at = pending.iter().position(|request| request["id"] == id.as_str())?;
            Some(pending.remove(at))
        }
    }
}

/// Take a refused effect back, unless something newer has already replaced it.
fn lift(effect: &Effect, before: &Value, value: &mut Value) {
    if before.is_null() { return; }
    match effect {
        Effect::None => {}
        Effect::Config(patch) => {
            for (key, old) in before.as_object().into_iter().flatten() {
                if value["config"][key] == patch[key] { value["config"][key] = old.clone(); }
            }
        }
        Effect::Stopping => if value["status"] == "stopping" { value["status"] = before.clone(); },
        Effect::Answered(id) => if let Some(pending) = value["pending"].as_array_mut()
            && !pending.iter().any(|request| request["id"] == id.as_str()) { pending.insert(0, before.clone()); },
    }
}

/// Lay the open chat's unanswered commands over the record again: the stream may just have said what was true before them.
pub fn overlay(s: &mut State) {
    let Some(session) = &mut s.session else { return };
    for job in s.lanes.0.get_mut(&session.chat_id).into_iter().flatten() {
        if let Some(before) = lay(&job.effect, &mut session.value) { job.before = before; }
    }
}

/// Give the open chat a command. Its effect shows now; the request leaves once the chat's earlier ones are answered.
pub fn give(s: &mut State, command: Command) {
    let Some(session) = &mut s.session else { return };
    let (client, chat) = session.action_client();
    let shows = command.effect != Effect::None;
    if shows { session.folded(); }
    s.lanes.0.entry(chat).or_default().push_back(Job {
        run: Some(command.run), done: command.done, effect: command.effect, before: Value::Null, sent: command.sent,
        client: client.keyed(&command.key), given: Instant::now(), started: None, answer: None, lost: Arc::default(), drawn: (false, false),
    });
    if shows { s.apply_session(); }
    pump(s);
}

/// Start what may leave and settle what was answered. `true` when something the window draws has changed.
pub fn pump(s: &mut State) -> bool {
    let mut settled = Vec::new();
    let mut changed = false;
    s.lanes.0.retain(|chat, lane| {
        while let Some(job) = lane.front_mut() {
            if let Some(run) = job.run.take() {
                job.started = Some(Instant::now());
                job.answer = Some(work(run, job.client.clone(), chat.clone(), job.lost.clone()));
            }
            let reply = match job.answer.as_ref().map(Receiver::try_recv) {
                Some(Ok(reply)) => reply,
                Some(Err(TryRecvError::Disconnected)) | None => Err(ClientError::Transport("the request ended without an answer".into())),
                Some(Err(TryRecvError::Empty)) => break,
            };
            settled.extend(lane.pop_front().map(|job| (chat.clone(), job, reply)));
        }
        for job in lane.iter_mut().filter(|job| job.sent.is_some()) {
            let drawn = (job.given.elapsed() >= SLOW, job.lost.load(Ordering::Relaxed));
            changed |= std::mem::replace(&mut job.drawn, drawn) != drawn;
        }
        !lane.is_empty()
    });
    changed |= !settled.is_empty();
    for (chat, job, reply) in settled { settle(s, &chat, job, reply); }
    changed
}

fn settle(s: &mut State, chat: &str, job: Job, reply: Reply) {
    if let Err(error) = &reply {
        // A request the server no longer knows was settled elsewhere; its card must not come back.
        let gone = matches!(error, ClientError::Http { status: 404 | 409 | 410, .. }) && matches!(job.effect, Effect::Answered(_));
        let shown = s.session.as_ref().is_some_and(|session| session.chat_id == chat);
        if let Some(session) = s.session.as_mut().filter(|_| shown).or_else(|| s.tab_lifecycle.reader_of(chat)) && !gone {
            lift(&job.effect, &job.before, &mut session.value);
            session.folded();
        }
        if shown && job.effect != Effect::None { s.apply_session(); }
        if let Some(sent) = job.sent {
            let kept = give_back(s, chat, sent);
            s.toasts.push("send-failed", &format!("Could not send: {error}{kept}"), toasts::Kind::Danger, s.now);
        }
    }
    (job.done)(s, reply);
}

/// Put a prompt that was not taken back in its chat's composer, or in the stash when something new is being written there.
pub fn give_back(s: &mut State, chat: &str, sent: Sent) -> &'static str {
    if s.session.as_ref().is_some_and(|session| session.chat_id == chat) {
        if s.draft.text.trim().is_empty() && s.composer.images.is_empty() && s.composer.pastes.is_empty() {
            s.draft = rune::TextEdit::new(&sent.text);
            s.draft.focused = true;
            (s.composer.images, s.composer.refs, s.composer.pastes) = (sent.images, sent.refs, sent.pastes);
            s.composer.attempt = Some(sent.attempt);
            return "";
        }
    } else {
        let key = s.tab_lifecycle.reader_of(chat).map_or(sent.draft_key, |session| crate::tab_state::canonical(session));
        if s.tab_lifecycle.take_draft(&key).or_else(|| s.prefs.tab_draft(&key)).is_none_or(|draft| draft.trim().is_empty())
            && s.tab_lifecycle.edit_draft(&key, &mut s.prefs, |_| sent.text.clone()) {
            s.attachment_drafts.capture(&key, &sent.images, &sent.refs, &sent.pastes);
            return ". It is back in its chat's composer";
        }
    }
    crate::stash_ui::keep(s, &sent.text, &sent.images);
    ". It is in the stash"
}

#[cfg(test)]
pub fn idle(s: &State) -> bool { s.lanes.0.is_empty() }

/// The window's own turn: settle what was answered and ask to be woken while something is on its way.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let changed = pump(s);
    let youngest = s.lanes.0.values().filter_map(|lane| lane.front()?.started).max();
    if let Some(started) = youngest {
        tx.wake_after(Duration::from_millis(if started.elapsed() < Duration::from_secs(1) { 16 } else { 120 }));
    }
    changed
}

/// The window is going: give what is on its way two seconds, then keep every prompt that did not make it as its chat's draft.
pub fn finish(s: &mut State) {
    let until = Instant::now() + Duration::from_secs(2);
    while !s.lanes.0.is_empty() && Instant::now() < until {
        pump(s);
        std::thread::sleep(Duration::from_millis(5));
    }
    for (chat, lane) in std::mem::take(&mut s.lanes.0) {
        for sent in lane.into_iter().filter_map(|job| job.sent) { give_back(s, &chat, sent); }
    }
    crate::composer_ui::save_draft_now(s);
}

/// A still of a prompt whose answer was lost.
pub fn scene(s: &mut State, light: bool) {
    crate::queue_ui::scene_delivery(s, light);
    let Some((client, chat)) = s.session.as_ref().map(|session| session.action_client()) else { return };
    let (tx, rx) = channel();
    std::mem::forget(tx);
    let text = "Then run the tests again and tell me what changed".to_string();
    let attempt = Attempt { key: "k".into(), text: text.clone(), mode: "normal", image_ids: Vec::new(), attachments: Vec::new(), compact_first: false };
    s.lanes.0.entry(chat).or_default().push_back(Job {
        run: None, done: Box::new(|_, _| {}), effect: Effect::None, before: Value::Null, client, given: Instant::now(), started: Some(Instant::now()), answer: Some(rx),
        sent: Some(Sent { draft_key: String::new(), text, images: Vec::new(), refs: Vec::new(), pastes: Vec::new(), attempt }),
        lost: Arc::new(AtomicBool::new(true)), drawn: (true, true),
    });
}

/// The prompt still on its way, above the composer, once that has taken longer than a glance.
pub fn row_of(s: &State) -> Option<El> {
    let job = s.lanes.0.get(&s.session.as_ref()?.chat_id)?.iter().find(|job| job.sent.is_some() && job.drawn.0)?;
    let (t, sent) = (&s.theme, job.sent.as_ref()?);
    let words = if job.drawn.1 { "No answer yet, trying again" } else { "Sending" };
    let mark = ui::icon("lead", icons::RAYS, 13.0, t.muted);
    let mark = crate::indicator::indicator(mark, rune::LoopSpec::rotation(2.6));
    Some(crate::composer_ui::stack_card(s, t, "sending-card")
        .role("status").label(words)
        .transition(Transition::opacity())
        .transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .transition_opacity_motion(theme::ENTER, rune::Anim::INSTANT)
        .child(row().w_full().min_h(36.0).px(12.0).py(8.0).gap(8.0).center_y()
            .child(mark)
            .child(text(words).font(TextStyle::new(12.0, 600.0).lh(16.0)).color(t.muted).shrink_by(0.0))
            .child(text(sent.text.clone()).key("sending-prompt").font(theme::small()).color(t.text_2).max_lines(1).grow(1.0).min_w(0.0).shrink())))
}
