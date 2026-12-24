//! Voice dictation in Rune (`voice-input-design.md` sections 7, 8 and 10): the composer's mic
//! button and recording strip, the capture state machine over `voice_capture`, the upload through
//! `awui_client::Client::transcribe_voice`, the caret insertion, the Mod+Shift+D chord, and the
//! Settings → Voice rows. Wording, mode rules, time label and insertion come from `awui_view::voice`
//! and match `src/web/voice.ts` and `Dictation.tsx`; the button and strip reuse the composer's
//! `ui::icon_button` size and radius, `theme::SPRING_ANIM`, `pulse()` and the surface tokens.

use std::time::{Duration, Instant};

use rune::{El, KeyEvent, TextEdit, Transition, Tx, el, row, text};
use rune_kit::TextInput;

use awui_api::{VoiceMode, VoiceProvider};
use awui_view::voice::{FLIGHT, drop_at, thinking_level, DictationPhase, DictationStep, dictate_escape, dictate_press, dictate_release, insert_voice, voice_elapsed};

use crate::State;
use crate::theme;
use crate::ui::{icon_button, icons};
use crate::voice_capture::{self, Recorder};

/// The server's recording cap, and the byte cap the strip's errors name.
const LIMIT_MS: u32 = voice_capture::MAX_SECONDS * 1000;

/// What a dictation is doing now; `None` in State means idle.
pub struct Active {
    pub phase: DictationPhase,
    /// A real instant: the app's frame clock (`s.now`) stands still while the window is idle.
    pub started_at: Instant,
    pub recorder: Option<Recorder>,
    pub rx: Option<std::sync::mpsc::Receiver<Result<awui_api::VoiceTranscript, String>>>,
    /// The draft the words were spoken for (`composer_ui::draft_key`): another tab may be open when they arrive.
    pub draft: Option<String>,
}

/// The voice state Rune keeps beside the composer's send bookkeeping.
pub struct VoiceState {
    pub active: Option<Active>,
    /// The server's `voiceMode` from bootstrap: `None` because no provider is configured, or because
    /// a limited session has no `chat.write` grant. The web hides the button in that case.
    pub mode: Option<VoiceMode>,
    /// The saved language, for the request.
    pub language: String,
    /// The Settings → Voice provider select's open state.
    pub provider_select: rune_kit::SelectState,
    /// Whether this session may write a chat (`grants` is empty or includes `chat.write`), as the web gates the mic.
    pub can_write: bool,
    /// The chord is down: its key repeats, which carry no mark of their own, do nothing.
    pub chord_held: bool,
    /// The pointer holds the button down, or just let go: the `on_press` that follows is that hold's own.
    pub pointer_held: bool,
    /// A fake recorder for scenes and tests (never a real mic).
    pub fake: bool,
    /// The server can read replies aloud (`voiceSpeak` and `chat.write`).
    pub speak: bool,
    /// The reply being read aloud now, if any.
    pub reading: Option<Reading>,
    read_serial: u64,
    /// The drop on its way between the mic, the island and the prompt.
    flight: Option<Flight>,
    /// The drop has reached the island, which is dictation's face from then until it ends.
    pub(crate) landed: bool,
    /// The face's bars, oldest first, how many have been, when the next is due, and when transcribing began.
    bars: std::collections::VecDeque<f32>,
    beat: u64,
    due: f64,
    settled: Option<f64>,
    /// Where the face was last laid out: what the drop falls out of has begun to shrink by then.
    pub(crate) face: [f32; 4],
}

/// A drop in the air: rising into the island, falling into the prompt with the words, or falling home without them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Way { Rise, Words, Home }

struct Flight { way: Way, since: Option<f64> }

/// One answer from a reading's worker: the serial of the reading it belongs to, and its audio or refusal.
type ReadMsg = (u64, Result<Vec<u8>, String>);

/// One reply being read aloud: pieces of its speech text fetched in order on a worker thread,
/// played one at a time on the audio device, the next piece fetched while the current one plays.
pub struct Reading {
    /// The turn whose reply is being read: its button shows Stop reading while this is set.
    pub turn: String,
    /// The chat the reading began in; a chat switch stops it.
    chat: Option<String>,
    /// The reading serial; an answer from any other reading is dropped.
    serial: u64,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<ReadMsg>,
    /// A test's injecting sender, kept open so the reading stays live without a worker.
    keep: Option<std::sync::mpsc::Sender<ReadMsg>>,
    queued: std::collections::VecDeque<Vec<u8>>,
    playing: Option<crate::voice_playback::Player>,
    /// The worker has finished sending every piece.
    done: bool,
}

impl Reading {
    /// A reading held open for a scene or a test: no worker, no sound, the button just shows Stop reading.
    pub fn staged(turn: &str, chat: Option<String>) -> Reading {
        let (tx, rx) = std::sync::mpsc::channel();
        Reading { turn: turn.to_string(), chat, serial: u64::MAX, stopped: Default::default(), rx, keep: Some(tx), queued: Default::default(), playing: None, done: false }
    }
    /// Inject one answer on the reading's channel as its worker would (a test stands in for it).
    pub fn send(&self, serial: u64, audio: Result<Vec<u8>, String>) {
        if let Some(keep) = &self.keep { let _ = keep.send((serial, audio)); }
    }
}

impl Default for VoiceState {
    fn default() -> Self { Self { active: None, mode: None, language: String::new(), provider_select: Default::default(), can_write: true, chord_held: false, pointer_held: false, fake: false, speak: false, reading: None, read_serial: 0, flight: None, landed: false, bars: Default::default(), beat: 0, due: 0.0, settled: None, face: [0.0; 4] } }
}

impl VoiceState {
    pub fn phase(&self) -> DictationPhase { self.active.as_ref().map_or(DictationPhase::Idle, |a| a.phase) }
    pub fn recording(&self) -> bool { self.phase() == DictationPhase::Recording }
    /// Dictation is under way: the island is its face, or about to be.
    pub fn speaking(&self) -> bool { self.active.is_some() }
    /// A cheap version of what the answer's read-aloud button draws: whether the server speaks and
    /// which turn is being read, so a memoized transcript row rebuilds when either changes.
    pub fn read_version(&self) -> u64 {
        let turn = self.reading.as_ref().map_or(0, |reading| {
            let mut hash = 0xcbf29ce484222325u64;
            for byte in reading.turn.bytes() { hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3); }
            hash
        });
        (u64::from(self.speak) << 63) ^ turn
    }
    /// A live recording's elapsed label (`0:07`), capped at five minutes.
    pub fn elapsed(&self) -> String {
        voice_elapsed(self.active.as_ref().map_or(0.0, |active| active.started_at.elapsed().as_secs_f64() * 1000.0))
    }
}

/// The server's mode from a settings draft: configured only when the provider has what it needs,
/// matching `voiceModeOf` in `src/server/voice.ts`.
pub fn mode_of(provider: Option<VoiceProvider>, endpoint: &str, model: &str, whisper_model: &str, shortcut_mode: VoiceMode) -> Option<VoiceMode> {
    let configured = match provider {
        Some(VoiceProvider::OpenaiCompatible) => !endpoint.trim().is_empty() && !model.trim().is_empty(),
        Some(VoiceProvider::WhisperCli) => whisper_model.trim().starts_with('/'),
        None => false,
    };
    configured.then_some(shortcut_mode)
}

/// Take the saved voice fields from a Settings document: the mode, language and provider flag.
/// `voice_mode` is the server's own `voiceMode` when bootstrap carries it (settings save does not).
pub fn apply_values(s: &mut State, values: &awui_api::SettingsValues, voice_mode: Option<Option<VoiceMode>>) {
    s.voice.language = values.voice_language.clone();
    let mode = match voice_mode {
        Some(mode) => mode,
        None => mode_of(values.voice_provider, &values.voice_endpoint, &values.voice_model, &values.voice_whisper_model, values.voice_shortcut_mode),
    };
    s.voice.mode = if s.voice.can_write { mode } else { None };
    s.voice.speak = s.voice.can_write && speaks(values);
    if !s.voice.speak { stop_reading(s); }
}

/// The web's `speaks`: an OpenAI-compatible provider with an endpoint and a speak model can read aloud.
pub fn speaks(values: &awui_api::SettingsValues) -> bool {
    values.voice_provider == Some(VoiceProvider::OpenaiCompatible)
        && !values.voice_endpoint.trim().is_empty()
        && !values.voice_speak_model.trim().is_empty()
}

/// The platform the chord rule expects: Rune reports ⌘ as `cmd` on macOS, Ctrl elsewhere.
fn mac() -> bool { cfg!(target_os = "macos") }

/// Whether this key event is the web's `isDictateKey` chord (Mod+Shift+D, no Alt).
pub fn is_dictate(ev: &KeyEvent) -> bool {
    let shift = ev.mods.shift;
    let alt = ev.mods.alt;
    let mut event_key = None;
    // The editor delivers `Key::Command('d')` for a chord, and native `Text` with modifiers elsewhere.
    match &ev.key {
        rune::Key::Command(c) if c.eq_ignore_ascii_case(&'d') => event_key = Some("KeyD"),
        rune::Key::Text(t) if t.eq_ignore_ascii_case("d") => event_key = Some("KeyD"),
        _ => {}
    }
    let Some(code) = event_key else { return false };
    awui_view::shortcuts::is_dictate_key(code, ev.mods.ctrl, ev.mods.cmd, alt, shift, mac())
}

/// The window-wide key-release hook (`App::on_key_up_capture`): letting go of the chord ends a hold
/// capture. Returns false so the release reaches the elements too.
pub fn key_up(s: &mut State, _ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if std::mem::take(&mut s.voice.chord_held) { release(s); }
    false
}

/// The global key handler's dictation leg: Mod+Shift+D starts or stops when no dialog owns it, and
/// is nobody's key while no provider is configured.
pub fn key_down(s: &mut State, ev: &KeyEvent) -> bool {
    if s.voice.mode.is_none() || s.settings.open || s.palette_open || !is_dictate(ev) { return false; }
    if !std::mem::replace(&mut s.voice.chord_held, true) { press(s); }
    true
}

/// Start a capture: the fake recorder for scenes/tests, otherwise cpal on its own thread.
pub fn start(s: &mut State) {
    if s.voice.active.is_some() { return; }
    let recorder = if s.voice.fake { Recorder::fake() } else { Recorder::start() };
    let draft = crate::composer_ui::draft_key(s);
    s.voice.active = Some(Active { phase: DictationPhase::Recording, started_at: Instant::now(), recorder: Some(recorder), rx: None, draft });
    s.voice.flight = Some(Flight { way: Way::Rise, since: None });
    s.voice.landed = false;
    s.voice.bars.clear();
    s.voice.settled = None;
    s.island.close();
    s.island.dirty = true;
}

/// Dictation is over: the island goes back to what it said, and the drop falls out of it.
fn end(s: &mut State, way: Way) {
    s.voice.active = None;
    s.voice.flight = std::mem::take(&mut s.voice.landed).then_some(Flight { way, since: None });
    s.island.spoken();
    s.island.dirty = true;
}

/// Stop the capture and upload the WAV. The device is let go and the WAV built on the upload's own
/// thread: a sound server that hangs must not hang the window. What went wrong comes back as its answer.
pub fn stop(s: &mut State) {
    let client = crate::metadata_client(s);
    let language = Some(s.voice.language.trim().to_string()).filter(|tag| !tag.is_empty() && tag != "auto");
    let Some(active) = s.voice.active.as_mut() else { return };
    let Some(recorder) = active.recorder.take() else { return };
    let duration = (active.started_at.elapsed().as_millis() as u32).clamp(1, LIMIT_MS);
    let (tx, rx) = std::sync::mpsc::channel();
    active.phase = DictationPhase::Transcribing;
    active.rx = Some(rx);
    std::thread::spawn(move || {
        let result = recorder.stop().map_err(|error| error.message()).and_then(|wav| {
            let client = client.ok_or("Could not reach the awui server")?;
            client.transcribe_voice(&wav, "audio/wav", Some(duration), language.as_deref()).map_err(|error| error.to_string())
        });
        let _ = tx.send(result);
    });
}

/// Stop and discard: the device is released (off the window's thread) and no upload starts.
pub fn cancel(s: &mut State) {
    let Some(active) = s.voice.active.take() else { return };
    if let Some(recorder) = active.recorder { std::thread::spawn(move || drop(recorder)); }
    end(s, Way::Home);
}

/// A press from the button or chord, per the hold/toggle rule.
pub fn press(s: &mut State) {
    let mode = s.voice.mode.unwrap_or_default();
    let phase = s.voice.phase();
    match dictate_press(mode, phase) {
        DictationStep::Start => start(s),
        DictationStep::Stop => stop(s),
        _ => {}
    }
}

/// A release from the button or chord: hold mode stops the capture.
pub fn release(s: &mut State) {
    let mode = s.voice.mode.unwrap_or_default();
    let phase = s.voice.phase();
    if dictate_release(mode, phase) == DictationStep::Stop { stop(s); }
}

/// Escape cancels a recording or upload; idle Escape keeps its other meaning.
pub fn escape(s: &mut State) -> bool {
    if dictate_escape(s.voice.phase()) == DictationStep::Cancel { cancel(s); true } else { false }
}

/// Poll the upload's answer (called from the frame poll). `true` when the state changed.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = tick(s, tx);
    changed |= poll_reading(s, tx);
    if let Some(active) = s.voice.active.as_ref().filter(|active| active.phase == DictationPhase::Recording) {
        // A capture that ended by itself failed or reached a cap: stopping says why, or sends what it has.
        let ended = active.started_at.elapsed() >= Duration::from_millis(LIMIT_MS.into()) || active.recorder.as_ref().is_some_and(Recorder::ended);
        if s.voice.mode == Some(VoiceMode::Hold) && !s.window_focused {
            // Another window took the focus, and with it the release that would have ended this.
            s.voice.chord_held = false;
            cancel(s);
            changed = true;
        } else if ended {
            stop(s);
            changed = true;
        } else {
            crate::wake_again(tx, Duration::from_millis(200));
        }
    }
    let Some(active) = s.voice.active.as_ref() else { return changed };
    if active.phase != DictationPhase::Transcribing { return changed; }
    let Some(rx) = active.rx.as_ref() else { return changed };
    match rx.try_recv() {
        Ok(result) => {
            let draft = s.voice.active.take().and_then(|active| active.draft);
            changed = true;
            end(s, if result.as_ref().is_ok_and(|transcript| !transcript.text.trim().is_empty()) { Way::Words } else { Way::Home });
            match result {
                Ok(transcript) => {
                    let spoken = transcript.text.trim().to_string();
                    if spoken.is_empty() {
                        s.toasts.push("dictation", "No speech was transcribed", crate::toasts::Kind::Warn, s.now);
                    } else {
                        deliver(s, draft, &spoken);
                    }
                }
                Err(error) => s.toasts.push("dictation", &error, crate::toasts::Kind::Warn, s.now),
            }
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => crate::wake_again(tx, Duration::from_millis(50)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            end(s, Way::Home);
            changed = true;
            s.toasts.push("dictation", "The transcription was cancelled", crate::toasts::Kind::Warn, s.now);
        }
    }
    changed
}

// ------------------------------------------------------------------ read aloud

/// Start or stop reading one reply aloud: pressing the reading reply's button stops it, any other starts.
pub fn toggle_reading(s: &mut State, turn_id: &str, markdown: &str) {
    if s.voice.reading.as_ref().is_some_and(|reading| reading.turn == turn_id) {
        stop_reading(s);
    } else {
        start_reading(s, turn_id, markdown);
    }
}

/// Start reading one reply aloud, replacing any reply already being read. The text becomes pieces of
/// at most the server's bound; a worker thread fetches them in order and sends each as it arrives.
pub fn start_reading(s: &mut State, turn_id: &str, markdown: &str) {
    let text = awui_view::read_aloud::speech_text(markdown);
    let chunks = awui_view::read_aloud::speech_chunks_default(&text);
    if chunks.is_empty() {
        return;
    }
    stop_reading(s);
    let chat = s.session.as_ref().map(|session| session.chat_id.clone());
    let Some(client) = crate::metadata_client(s) else { return };
    s.voice.read_serial = s.voice.read_serial.wrapping_add(1);
    let serial = s.voice.read_serial;
    let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel::<ReadMsg>();
    let stop_flag = stopped.clone();
    s.voice.reading = Some(Reading { turn: turn_id.to_string(), chat, serial, stopped, rx, keep: None, queued: Default::default(), playing: None, done: false });
    std::thread::spawn(move || {
        for chunk in chunks {
            if stop_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
            let audio = client.speak(&chunk).map_err(|error| api_message(&error));
            let failed = audio.is_err();
            if tx.send((serial, audio)).is_err() || failed { break; }
        }
    });
}

/// The server's own sentence for a refused read, never a status code and wire name.
fn api_message(error: &awui_api::ApiError) -> String {
    match error {
        awui_api::ApiError::Http { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// Stop the reading (if any) and drop its player at once, so the sound stops.
pub fn stop_reading(s: &mut State) {
    if let Some(reading) = s.voice.reading.take() {
        reading.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
        s.voice.read_serial = s.voice.read_serial.wrapping_add(1);
    }
}

/// Whether a reply is being read aloud because its chat closed or changed under it: the web stops
/// a reading on a chat switch or close, as a send does.
pub fn stop_reading_for_chat(s: &mut State) {
    let current = s.session.as_ref().map(|session| session.chat_id.clone());
    let stale = s.voice.reading.as_ref().is_some_and(|reading| reading.chat != current);
    if stale { stop_reading(s); }
}

/// Drain the reading's answer channel, queue the pieces as they arrive, and keep one playing.
/// Only answers for the current reading's serial are kept; a stopped or replaced reading's late
/// answer is dropped. `true` when anything the screen draws changed.
pub fn poll_reading(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        let Some(reading) = s.voice.reading.as_ref() else { return changed };
        let mine = reading.serial;
        // Collect before borrowing mutably: an answer can end or replace the reading.
        let (message, disconnected) = match reading.rx.try_recv() {
            Ok(message) => (Some(message), false),
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => (None, true),
        };
        let Some(reading) = s.voice.reading.as_mut() else { return true };
        if let Some((serial, result)) = message {
            if serial != mine { continue; }
            changed = true;
            match result {
                Ok(bytes) => reading.queued.push_back(bytes),
                Err(error) => {
                    let turn = reading.turn.clone();
                    let now = s.now;
                    stop_reading(s);
                    s.toasts.push(&format!("read-aloud-{turn}"), &error, crate::toasts::Kind::Warn, now);
                    return true;
                }
            }
        }
        if disconnected {
            reading.done = true;
            break;
        }
    }
    let playing_fake = s.voice.fake;
    let Some(reading) = s.voice.reading.as_mut() else { return changed };
    // A staged reading has no worker to close its channel: it stays reading until stopped.
    if reading.keep.is_some() {
        return changed;
    }
    // The current piece has played out (or was never started): start the next queued one.
    let finished = reading.playing.as_ref().is_none_or(|player| player.finished());
    if finished {
        reading.playing = None;
        if let Some(bytes) = reading.queued.pop_front() {
            let started = if playing_fake { Ok(crate::voice_playback::Player::fake(&bytes)) } else { crate::voice_playback::Player::start(bytes) };
            match started {
                Ok(player) => reading.playing = Some(player),
                Err(error) => {
                    let turn = reading.turn.clone();
                    let now = s.now;
                    stop_reading(s);
                    s.toasts.push(&format!("read-aloud-{turn}"), &error.message(), crate::toasts::Kind::Warn, now);
                    return true;
                }
            }
            changed = true;
        }
    }
    let all_done = reading.done && reading.queued.is_empty() && reading.playing.as_ref().is_none_or(|player| player.finished());
    if all_done {
        stop_reading(s);
        return true;
    }
    tx.wake_after(Duration::from_millis(25));
    changed
}

/// How much sound one bar holds, in seconds (the web's `BAR_MS`), and with no motion how often they change place.
const BEAT: f64 = 0.072;
const BEAT_STILL: f64 = 0.25;
/// The most bars the widest face shows.
const BARS: usize = 50;

/// The drop's flight and the face's bars, on the window's clock.
fn tick(s: &mut State, tx: &mut Tx) -> bool {
    let (now, still) = (s.now, s.reduced_motion());
    let mut changed = false;
    if let Some(flight) = s.voice.flight.as_mut() {
        let since = *flight.since.get_or_insert(now);
        // Falling, nothing catches it: it spreads on what it lands on for as long again.
        let over = still || now - since >= if flight.way == Way::Rise { FLIGHT } else { 2.0 * FLIGHT };
        changed = true;
        tx.wake_after(Duration::ZERO);
        if over {
            if flight.way == Way::Rise {
                s.voice.landed = true;
                s.voice.due = now;
                s.island.caught();
                s.island.dirty = true;
            }
            s.voice.flight = None;
        }
    }
    if !s.voice.landed || !s.voice.speaking() { return changed; }
    let beat = if still { BEAT_STILL } else { BEAT };
    if now >= s.voice.due {
        let listening = s.voice.recording();
        if listening {
            let level = s.voice.active.as_ref().and_then(|active| active.recorder.as_ref()).map_or(0.0, |recorder| recorder.level((beat * 1000.0) as u32));
            s.voice.bars.push_back(level);
            while s.voice.bars.len() > BARS { s.voice.bars.pop_front(); }
            s.voice.beat += 1;
        } else {
            s.voice.settled.get_or_insert(now);
        }
        // A stall is not replayed bar by bar.
        s.voice.due = (s.voice.due + beat).max(now);
        changed = listening || !still;
    }
    crate::wake_again(tx, Duration::from_secs_f64((s.voice.due - now).max(0.001)));
    changed
}

/// Put the words where they were spoken: the open composer, or the end of that chat's saved draft when
/// another tab was opened meanwhile. A chat whose tab is gone (or has just been sent) leaves them to the open one.
fn deliver(s: &mut State, draft: Option<String>, spoken: &str) {
    let elsewhere = draft.filter(|key| crate::composer_ui::draft_key(s).as_ref() != Some(key));
    let kept = elsewhere.is_some_and(|key| s.tab_lifecycle.edit_draft(&key, &mut s.prefs, |saved| insert_voice(saved, awui_view::strings::utf16_len(saved), spoken).text));
    if !kept { apply_transcript(s, spoken); }
}

/// Insert the transcript at the draft's caret, keeping both sides and the image refs, and refocus the composer.
pub fn apply_transcript(s: &mut State, transcript: &str) {
    let before = s.draft.text.clone();
    let (_, end) = s.draft.range();
    let caret = awui_view::strings::utf16_len(&before[..end.min(before.len())]);
    let joined = insert_voice(&before, caret, transcript);
    let refs = awui_view::image_tags::refs_after_text_edit(&s.composer.refs, &before, &joined.text);
    let mut draft = TextEdit::new(&joined.text);
    draft.focused = true;
    let bytes = byte_offset(&joined.text, joined.caret);
    draft.set_caret(bytes);
    s.draft = draft;
    s.composer.refs = refs;
    s.recall = None;
    crate::composer_ui::save_draft_now(s);
}

fn byte_offset(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (at, ch) in text.char_indices() {
        if units >= utf16 { return at; }
        units += ch.len_utf16();
    }
    text.len()
}

// ------------------------------------------------------------------ composer

/// The composer's mic button: after Attach, before Stash, 28 px like `ui::icon_button`. Hidden when
/// no provider is configured (`mode` is `None`), as the web's `DictateButton` returns null.
pub fn composer_button(s: &State) -> Option<El> {
    let mode = s.voice.mode?;
    let t = &s.theme;
    let phase = s.voice.phase();
    let recording = phase == DictationPhase::Recording;
    let hold = mode == VoiceMode::Hold;
    let title = if hold { "Hold to dictate" } else { "Dictate" };
    let label = if recording { "Stop dictation" } else { "Dictate" };
    let chord = if mac() { "⌘⇧D" } else { "Ctrl+Shift+D" };
    let color = if recording { t.accent } else { t.muted };
    let button = icon_button("voice", icons::MIC, label, color, t).description(format!("{title} ({chord})")).checked(recording);
    if phase == DictationPhase::Transcribing { return Some(button.disabled(true).opacity(0.4)); }
    // `on_press` answers a click's release: a hold follows the press itself, and leaves `on_press` to the keyboard.
    Some(button
        .on_pressing_change(move |s: &mut State, held, _tx| {
            if !hold { return; }
            if held { start(s); } else { release(s); }
            // Escape during the hold leaves it idle, and the click that follows the release must not start again.
            s.voice.pointer_held = held || s.voice.phase() == DictationPhase::Idle;
        })
        .on_press(|s: &mut State| {
            if std::mem::take(&mut s.voice.pointer_held) { return; }
            if s.voice.recording() { stop(s); } else { press(s); }
        }))
}

/// How tall the face stands: a finger's target on a phone.
pub(crate) fn face_height() -> f32 { if crate::ui::narrow() { 56.0 } else { 46.0 } }
/// The widest the face gets.
pub(crate) const FACE_W: f32 = 340.0;
/// One bar and the space after it.
const BAR: f32 = 3.0;
const BAR_STEP: f32 = 6.0;
const WAVE_H: f32 = 28.0;

/// What the island says while it listens (the web's `VoiceFace`): the voice as it was a moment ago running off to the
/// left, the time, and the two ways out. Finished talking, the same bars settle and pass one swell along.
pub(crate) fn face(s: &State, width: f32) -> El {
    let t = &s.theme;
    let phone = crate::ui::narrow();
    let listening = s.voice.recording();
    // Held, letting go is what finishes it: a button nobody has a finger free for would only be in the way.
    let holding = listening && s.voice.mode == Some(VoiceMode::Hold);
    let (button, pad) = if phone { (44.0, 6.0) } else { (30.0, 8.0) };
    let round = |e: El| e.size(button, button).radius(button / 2.0).shrink_by(0.0);
    let say = |words: &str| text(words.to_string()).font(theme::small()).color(t.text_2).shrink_by(0.0);
    let inner = width - 2.0 - 2.0 * pad;
    let time = text(s.voice.elapsed()).font(theme::mono()).font_features([(*b"tnum", 1)]).color(t.text).shrink_by(0.0);
    let (words, ends) = if holding { (150.0, 26.0) } else if listening { (34.0, 2.0 * (button + 10.0)) } else { (92.0, 2.0 * (button + 10.0)) };
    let mut face = row().key("island-voice").role("group").label("Dictation").w(width - 2.0).h(face_height() - 2.0).px(pad).gap(10.0).center_y().shrink_by(0.0)
        .transition(Transition::opacity().combined(Transition::offset(0.0, 10.0)))
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .transition_opacity_motion(theme::ENTER, theme::LEAVE);
    if holding {
        let dot = el().key("island-voice-dot").size(8.0, 8.0).ml(8.0).radius(4.0).fill(t.danger).shrink_by(0.0);
        face = face.child(if s.reduced { dot } else { dot.looping(crate::pulse()) });
    } else {
        face = face.child(round(icon_button("voice-cancel", icons::X, "Cancel dictation", t.text_2, t)).fill(t.hover()).help("Cancel dictation (Esc)").on_press(|s: &mut State| cancel(s)));
    }
    face = face.child(wave(s, (inner - words - ends - 10.0).max(24.0)));
    face = face.child(if listening { time } else { say("Transcribing\u{2026}") });
    if holding {
        face = face.child(say("Release to finish").mr(8.0));
    } else if listening {
        face = face.child(round(icon_button("voice-finish", icons::CHECK, "Finish dictation", t.accent_fg, t)).fill(t.accent).hover(t.accent_hover).help("Finish and write the words").on_press(|s: &mut State| stop(s)));
    } else {
        face = face.child(el().key("voice-working").size(button, button).radius(button / 2.0).center().shrink_by(0.0).fill(t.hover()).child(crate::chat_ui::spinner(s, "voice-spin", 14.0, t.text_2)));
    }
    face.child(el().key("island-voice-status").role("status").label(if listening { "Listening\u{2026}" } else { "Transcribing\u{2026}" }).absolute(0.0, 0.0).size(1.0, 1.0))
}

/// The bars. Each keeps its own key and glides one place to the left in the time the next one takes, so the page is only
/// built when a bar is due and the frames between are Rune's.
fn wave(s: &State, width: f32) -> El {
    let t = &s.theme;
    let glide = rune::Curve::tween(BEAT as f32, rune::Easing::LINEAR);
    let listening = s.voice.recording();
    let many = (width / BAR_STEP) as usize + 1;
    let known = s.voice.bars.len();
    let mut wave = row().key("island-voice-wave").w(width).h(WAVE_H).clip_x().shrink_by(0.0);
    for i in 0..many {
        let left = width - BAR - i as f32 * BAR_STEP;
        let at = (left / width).clamp(0.0, 1.0);
        let heard = known.checked_sub(i + 1).map_or(0.0, |at| s.voice.bars[at]);
        let level = match s.voice.settled {
            _ if listening => heard,
            None => heard,
            Some(_) if s.reduced_motion() => 0.12,
            Some(since) => {
                let settle = (((s.now - since) / 0.42) as f32).clamp(0.0, 1.0);
                heard + (thinking_level(at, (s.now - since) * 1000.0) - heard) * settle * (2.0 - settle)
            }
        };
        let tall = (level * WAVE_H).max(BAR);
        // It fades as it gets older, and never ends in a cut.
        let ink = ((left + BAR) / 28.0).clamp(0.0, 1.0) * if listening { 0.35 + 0.65 * at } else { 0.45 + 0.55 * (level * 1.6).min(1.0) };
        wave = wave.child(el().key(format!("voice-bar-{}", s.voice.beat + (BARS - i) as u64)).absolute(left, (WAVE_H - tall) / 2.0).size(BAR, tall).radius(BAR / 2.0).fill(t.accent).opacity(ink)
            .frame_motion(glide).opacity_motion(glide).transition(Transition::none()));
    }
    wave
}

/// The drop in the air, over everything. `None` while nothing flies, or while one of its ends is not on the page.
pub(crate) fn drop_ui(s: &State) -> Option<El> {
    let flight = s.voice.flight.as_ref().filter(|_| !s.reduced_motion())?;
    let since = s.now - flight.since.unwrap_or(s.now);
    let rect = |key: &str| rune::memo::layout_with(key, |r| r);
    let middle = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    let mic = middle(rect("voice")?);
    let (from, to) = match flight.way {
        Way::Rise => {
            // The point of the island's foot nearest the mic, or the dot it is about to be.
            let island = rect("island")?;
            let inset = (island[2] / 2.0).min(crate::island_ui::height() / 2.0);
            (mic, (mic.0.clamp(island[0] + inset, island[0] + island[2] - inset), island[1] + island[3] - crate::island_ui::height() / 2.0))
        }
        // It drips off the island's foot into the words, or leaves by the end nearest the mic.
        Way::Words => ((s.voice.face[0] + s.voice.face[2] / 2.0, s.voice.face[1] + s.voice.face[3] - 8.0), prompt_end(s, rect("composer-input")?)),
        Way::Home => ((s.voice.face[0] + s.voice.face[3] / 2.0, s.voice.face[1] + s.voice.face[3] / 2.0), mic),
    };
    let ink = s.theme.accent;
    let mut shape = rune::Shape::new();
    if since < FLIGHT {
        // The drop and the tail it draws out: beads close enough behind each other to stay one body at full speed.
        for bead in 0..10 {
            let time = ((since - f64::from(bead) * 0.005) / FLIGHT) as f32;
            if time <= 0.0 { continue; }
            let (at, size) = (drop_at(from, to, flight.way == Way::Rise, time), 1.0 - 0.075 * bead as f32);
            let half = 8.0 * size * (at.long - at.thin).max(0.0);
            let (dx, dy) = (at.turn.cos() * half, at.turn.sin() * half);
            shape = shape.line([at.x - dx, at.y - dy], [at.x + dx, at.y + dy], 16.0 * size * at.thin, rune::LineCap::Round, ink);
        }
    } else {
        let spread = 1.0 - (1.0 - ((since / FLIGHT - 1.0) as f32).clamp(0.0, 1.0)).powi(2);
        let (w, h) = (16.0 * (1.0 + 3.0 * spread), 16.0 * (1.0 + 1.4 * spread));
        shape = shape.rounded_rect([to.0 - w / 2.0, to.1 - h / 2.0, w, h], h / 2.0, ink.alpha(0.55 * (1.0 - spread)));
    }
    let window = rect("root")?;
    Some(el().key("voice-drop").absolute(0.0, 0.0).size(window[2], window[3]).inert().shape(shape).transition(Transition::none()))
}

/// Where the new words end in the prompt.
// shortcut: judged from an average letter, since Rune tells nobody where a field's caret is; read the caret when it does.
fn prompt_end(s: &State, input: [f32; 4]) -> (f32, f32) {
    let line = s.draft.text.get(..s.draft.range().1).unwrap_or(&s.draft.text).rsplit('\n').next().unwrap_or_default().chars().count();
    let along = line as f32 * 7.4 * s.appearance.text_scale;
    let line_h = 22.5 * s.appearance.text_scale;
    (input[0] + 2.0 + along % (input[2] - 8.0).max(1.0), if along < input[2] && !s.draft.text.contains('\n') { input[1] + 4.0 + line_h / 2.0 } else { input[1] + input[3] - 4.0 - line_h / 2.0 })
}

// ------------------------------------------------------------------ settings

/// Whether voice settings are editable: the web's `voiceEditable` (editable and the launch is editable).
fn voice_editable(s: &State) -> bool {
    let Some(draft) = s.settings.draft.as_ref() else { return false };
    let view = draft.view();
    view.editable && view.writable && view.server.launch_editable.unwrap_or(view.editable)
}

/// The Settings → Voice rows, with the web's fields and words (`SettingsDialog.tsx` 1237-1277).
pub fn settings_rows(s: &State) -> Vec<crate::settings_ui::SettingRow> {
    let t = &s.theme;
    let Some(draft) = s.settings.draft.as_ref() else { return Vec::new() };
    let values = &draft.values;
    let editable = voice_editable(s);
    let f = &s.settings.fields;
    let provider = values.voice_provider;
    let has_key = values.has_voice_key;
    let dim = |e: El| if editable { e } else { e.opacity(0.55) };
    let input = |edit: &TextEdit, label: &str, placeholder: &str, get: fn(&mut State) -> &mut TextEdit, secure: bool, key: &str| {
        let mut field = TextInput::new(edit).label(label.to_string()).placeholder(placeholder.to_string()).width(Some(if crate::settings_ui::phone_rows() { crate::settings_ui::narrow_control_width() } else { 280.0 })).read_only(!editable).on_edit(get).on_change(|s: &mut State, _tx: &mut Tx| crate::settings_ui::sync(s));
        if secure { field = field.secure(); }
        dim(field.build(&s.kit).key(key.to_string()))
    };
    let picker = {
        let options = vec![
            rune_kit::SelectOption::new("", "Off"),
            rune_kit::SelectOption::new("openai-compatible", "OpenAI-compatible"),
            rune_kit::SelectOption::new("whisper-cli", "Local whisper-cli"),
        ];
        let current = match provider { None => "Off", Some(VoiceProvider::OpenaiCompatible) => "OpenAI-compatible", Some(VoiceProvider::WhisperCli) => "Local whisper-cli" };
        let width = if crate::settings_ui::phone_rows() { crate::settings_ui::narrow_control_width() } else { 220.0 };
        let mut pick = rune_kit::Select::options("voice-provider", &options)
            .current_label(Some(current))
            .label("Voice provider")
            .width(width)
            .open_state(&s.voice.provider_select, |s: &mut State| &mut s.voice.provider_select);
        if editable {
            pick = pick.on_choose(|s: &mut State, choice: &str, _| {
                let chosen = match choice {
                    "openai-compatible" => Some(VoiceProvider::OpenaiCompatible),
                    "whisper-cli" => Some(VoiceProvider::WhisperCli),
                    _ => None,
                };
                crate::settings_ui::edit(s, |d| d.values.voice_provider = chosen);
            });
        }
        pick.build(&s.kit, &mut Vec::new())
    };
    let mut rows = vec![
        crate::settings_ui::setting_row(t, "voice-provider".into(), "Provider", "Choose where awui sends microphone recordings for transcription.", picker, false),
    ];
    match provider {
        Some(VoiceProvider::OpenaiCompatible) => {
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-endpoint".into(),
                "Endpoint",
                "The server sends audio to this base URL followed by /audio/transcriptions.",
                input(&f.voice_endpoint, "Voice endpoint", "https://api.openai.com/v1", |s| &mut s.settings.fields.voice_endpoint, false, "field-voice-endpoint"),
                false,
            ));
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-model".into(),
                "Model",
                "The transcription model name on that endpoint.",
                input(&f.voice_model, "Voice model", "whisper-1", |s| &mut s.settings.fields.voice_model, false, "field-voice-model"),
                false,
            ));
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-speak-model".into(),
                "Read aloud model",
                "Reads replies through the same endpoint. Leave empty to turn it off.",
                input(&f.voice_speak_model, "Read aloud model", "tts-1", |s| &mut s.settings.fields.voice_speak_model, false, "field-voice-speak-model"),
                false,
            ));
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-speak-voice".into(),
                "Read aloud voice",
                "The voice name on that endpoint.",
                input(&f.voice_speak_voice, "Read aloud voice", "alloy", |s| &mut s.settings.fields.voice_speak_voice, false, "field-voice-speak-voice"),
                false,
            ));
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-api-key".into(),
                "API key",
                "Stored in config.yml on the server. Leave blank to keep the key or enter a dash to clear it.",
                input(&f.voice_key, "Voice API key", if has_key { "Key saved" } else { "Optional" }, |s| &mut s.settings.fields.voice_key, true, "field-voice-key"),
                false,
            ));
        }
        Some(VoiceProvider::WhisperCli) => {
            rows.push(crate::settings_ui::stack_row(
                t,
                "voice-whisper-model".into(),
                "Model file",
                "Absolute path to an installed Whisper model. The server needs whisper-cli and ffmpeg on PATH.",
                input(&f.voice_whisper_model, "Whisper model file", "/models/ggml-base.bin", |s| &mut s.settings.fields.voice_whisper_model, false, "field-voice-whisper"),
                false,
            ));
        }
        None => {}
    }
    let mode_choice = if values.voice_shortcut_mode == VoiceMode::Toggle { 1 } else { 0 };
    let mut mode_pick = crate::settings_ui::segmented_fit_enabled(t, "voice-mode", &["Hold", "Toggle"], mode_choice, editable, |s, i| {
        crate::settings_ui::edit(s, |d| d.values.voice_shortcut_mode = if i == 1 { VoiceMode::Toggle } else { VoiceMode::Hold });
    });
    if !editable { mode_pick = mode_pick.opacity(0.55); }
    rows.push(crate::settings_ui::setting_row(t, "voice-mode".into(), "Recording mode", "Hold the mic or shortcut to speak, or press once to start and again to stop.", mode_pick, false));
    rows.push(crate::settings_ui::stack_row(
        t,
        "voice-language".into(),
        "Language",
        "Use auto to detect speech or enter a language tag such as en or pt-BR.",
        input(&f.voice_language, "Voice language", "auto", |s| &mut s.settings.fields.voice_language, false, "field-voice-language"),
        true,
    ));
    rows
}

// ------------------------------------------------------------------ scenes

/// The island as dictation's face, with a sentence already spoken into its bars.
fn spoken(s: &mut State) {
    s.voice.landed = true;
    s.voice.beat = BARS as u64;
    s.voice.bars = (0..BARS).map(|i| { let i = i as f32; (0.5 + 0.5 * (i * 0.9).sin()) * (0.45 + 0.4 * (i * 0.23).sin()) }).collect();
}

/// `start-voice`: the start screen, where the island floats over the examples.
pub fn scene_start(s: &mut State) {
    s.voice.mode = Some(VoiceMode::Toggle);
    spoken(s);
    s.voice.active = Some(Active { phase: DictationPhase::Recording, started_at: Instant::now(), recorder: None, rx: None, draft: None });
}

/// `composer-voice-toggle`: listening until it is pressed again, so the face carries its two buttons.
pub fn scene_toggle(s: &mut State, light: bool) {
    scene_recording(s);
    s.set_scheme(light);
    s.voice.mode = Some(VoiceMode::Toggle);
}

/// `composer-voice-recording`: a held capture, elapsed shown.
pub fn scene_recording(s: &mut State) {
    scene_base(s, false);
    spoken(s);
    let started_at = Instant::now().checked_sub(Duration::from_secs(7)).unwrap_or_else(Instant::now);
    s.voice.active = Some(Active { phase: DictationPhase::Recording, started_at, recorder: None, rx: None, draft: None });
}

/// `composer-voice-transcribing`: the upload in flight, the bars settled and "Transcribing…".
pub fn scene_transcribing(s: &mut State, light: bool) {
    scene_base(s, light);
    spoken(s);
    // A headless run starts its clock at zero.
    s.voice.settled = Some(-0.6);
    s.voice.active = Some(Active { phase: DictationPhase::Transcribing, started_at: Instant::now(), recorder: None, rx: None, draft: None });
}

fn scene_base(s: &mut State, light: bool) {
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/plain.json")));
    if light { s.set_scheme(true); } else { s.set_scheme(false); }
    s.draft = TextEdit::new("Make the header sticky");
    s.draft.focused = true;
    s.voice.mode = Some(VoiceMode::Hold);
    s.voice.fake = true;
    s.now = 100.0;
}

/// `settings-voice`: Settings open on the Voice section, with a provider and fields filled in.
pub fn scene_settings(s: &mut State, light: bool) {
    s.load_fixture("showcase");
    if light { s.set_scheme(true); } else { s.set_scheme(false); }
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("voice");
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    if let Some(d) = s.settings.draft.as_mut() {
        d.values.voice_provider = Some(VoiceProvider::OpenaiCompatible);
        d.values.voice_endpoint = "https://api.openai.com/v1".into();
        d.values.voice_model = "whisper-1".into();
        d.values.voice_speak_model = "tts-1".into();
        d.values.voice_speak_voice = "nova".into();
        d.values.has_voice_key = true;
        d.values.voice_language = "auto".into();
        d.values.voice_shortcut_mode = VoiceMode::Hold;
    }
    s.settings.reseed();
    s.voice.mode = Some(VoiceMode::Hold);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_holds_or_toggles_and_escape_cancels() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.voice.mode = Some(VoiceMode::Toggle);
        s.voice.fake = true;
        press(&mut s);
        assert!(s.voice.recording(), "toggle press starts a capture");
        press(&mut s);
        assert!(!s.voice.recording(), "a second press stops it");
        cancel(&mut s);
        s.voice.mode = Some(VoiceMode::Hold);
        press(&mut s);
        assert!(s.voice.recording());
        release(&mut s);
        assert!(!s.voice.recording(), "release stops hold");
        press(&mut s);
        assert!(escape(&mut s));
        assert!(!s.voice.recording(), "escape discards");
    }

    #[test]
    fn a_transcript_lands_at_the_caret_and_keeps_both_sides() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        let mut draft = TextEdit::new("Check the inbox");
        draft.set_caret(9);
        s.draft = draft;
        apply_transcript(&mut s, " shared ");
        assert_eq!(s.draft.text, "Check the shared inbox");
        assert_eq!(s.draft.range().1, 16);
        assert!(s.draft.focused, "the composer takes focus back");
    }

    #[test]
    fn the_chord_starts_stops_and_waits_for_no_dialog() {
        let chord = KeyEvent { key: rune::Key::Command('d'), mods: rune::Mods { ctrl: cfg!(not(target_os = "macos")), cmd: cfg!(target_os = "macos"), shift: true, ..Default::default() } };
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.voice.mode = Some(VoiceMode::Toggle);
        s.voice.fake = true;
        assert!(key_down(&mut s, &chord));
        assert!(s.voice.recording(), "the chord starts a capture");
        assert!(key_down(&mut s, &chord));
        assert!(s.voice.recording(), "a key repeat of the held chord changes nothing");
        key_up(&mut s, &chord, &mut Tx::default());
        assert!(s.voice.recording(), "letting go does not stop a toggle");
        assert!(key_down(&mut s, &chord));
        assert!(!s.voice.recording(), "a second press stops it");
        key_up(&mut s, &chord, &mut Tx::default());
        cancel(&mut s);
        s.settings.open = true;
        assert!(!key_down(&mut s, &chord), "an open dialog keeps the chord");
        s.settings.open = false;
        let alt = KeyEvent { key: rune::Key::Command('d'), mods: rune::Mods { ctrl: true, shift: true, alt: true, ..Default::default() } };
        assert!(!key_down(&mut s, &alt), "Alt never joins the chord");
        let mut held = KeyEvent { key: rune::Key::Command('d'), mods: rune::Mods { ctrl: true, shift: true, ..Default::default() } };
        s.voice.mode = Some(VoiceMode::Hold);
        assert!(key_down(&mut s, &held));
        assert!(s.voice.recording());
        held.mods.shift = false;
        assert!(!key_down(&mut s, &held));
        key_up(&mut s, &held, &mut Tx::default());
        assert!(!s.voice.recording(), "releasing the chord stops a hold capture");
    }

    #[test]
    fn the_clock_counts_real_seconds_and_a_recording_outlives_its_first_frames() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        scene_recording(&mut s);
        assert_eq!(s.voice.elapsed(), "0:07");
        s.now = 9_000.0; // a window that sat idle for hours before the press
        s.voice.mode = Some(VoiceMode::Toggle);
        s.voice.active = None;
        press(&mut s);
        std::thread::sleep(Duration::from_millis(30));
        poll(&mut s, &mut Tx::default());
        assert!(s.voice.recording(), "nothing near the cap yet");
        assert_eq!(s.voice.elapsed(), "0:00");
        if let Some(active) = s.voice.active.as_mut() { active.started_at -= Duration::from_secs(300); }
        poll(&mut s, &mut Tx::default());
        assert_eq!(s.voice.phase(), DictationPhase::Transcribing, "five minutes is sent, not dropped");
    }

    #[test]
    fn the_chord_is_nobodys_while_no_provider_is_set() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.voice.fake = true;
        let chord = KeyEvent { key: rune::Key::Command('d'), mods: rune::Mods { ctrl: cfg!(not(target_os = "macos")), cmd: cfg!(target_os = "macos"), shift: true, ..Default::default() } };
        assert!(!key_down(&mut s, &chord));
        assert!(s.voice.active.is_none());
    }

    #[test]
    fn a_hold_ends_with_the_windows_focus() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.voice.mode = Some(VoiceMode::Hold);
        s.voice.fake = true;
        press(&mut s);
        s.window_focused = false;
        assert!(poll(&mut s, &mut Tx::default()));
        assert!(s.voice.active.is_none(), "dropped, not sent");
    }

    #[test]
    fn words_go_to_the_chat_they_were_spoken_in() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        scene_base(&mut s, false);
        let here = s.draft.text.clone();
        for tab in [awui_view::tabs::Tab { key: "t1".into(), session_id: Some("fake:other".into()), ..Default::default() }, awui_view::tabs::Tab { key: "start".into(), ..Default::default() }] {
            s.tab_lifecycle.state.tabs.push(tab);
        }
        s.prefs.set_tab_draft("fake:other", Some("Check"));
        deliver(&mut s, Some("fake:other".into()), "the inbox");
        assert_eq!(s.tab_lifecycle.take_draft("fake:other").as_deref(), Some("Check the inbox"), "a chat's tab reads its draft from here");
        deliver(&mut s, Some("start".into()), "a new chat");
        assert_eq!(s.prefs.tab_draft("start").as_deref(), Some("a new chat"));
        assert_eq!(s.draft.text, here, "the open composer is untouched");
        deliver(&mut s, Some("closed".into()), "please");
        assert!(s.draft.text.contains("please"), "a chat with no tab left leaves them here");
    }

    #[test]
    fn the_button_records_while_it_is_held_and_toggles_from_the_keyboard() {
        let mut s = State::new();
        scene_base(&mut s, false);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        let rect = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("voice")).expect("the mic").target;
        let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        assert!(rt.state.voice.recording(), "it listens while the mouse is down, not once it is let go");
        rt.pointer_up(x, y);
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        assert_eq!(rt.state.voice.phase(), DictationPhase::Transcribing, "letting go sends it, and starts no second one");
        rt.update(|s: &mut State, _tx| cancel(s));
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        rt.pointer_down(x, y);
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        rt.update(|s: &mut State, _tx| cancel(s));
        rt.pointer_up(x, y);
        for _ in 0..4 { rt.frame(1.0 / 120.0); }
        assert_eq!(rt.state.voice.phase(), DictationPhase::Idle, "a hold given up with Escape does not start again as the mouse lets go");
        rt.update(|_: &mut State, tx| tx.focus("voice", true));
        for want in [DictationPhase::Recording, DictationPhase::Transcribing] {
            rt.frame(1.0 / 120.0);
            rt.key(KeyEvent { key: rune::Key::Text(" ".into()), mods: rune::Mods::default() });
            rt.frame(1.0 / 120.0);
            assert_eq!(rt.state.voice.phase(), want, "Space starts, and Space again sends");
        }
    }

    const FRAME: f64 = 1.0 / 60.0;

    fn mounted(mut s: State) -> rune::Runtime<State> {
        s.voice.mode = Some(VoiceMode::Toggle);
        s.voice.fake = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        for _ in 0..30 { rt.frame(FRAME); }
        rt
    }
    fn at(rt: &rune::Runtime<State>, key: &str) -> Option<[f32; 4]> { rt.presented(key).map(|(rect, _)| rect) }
    fn run(rt: &mut rune::Runtime<State>, frames: usize) { for _ in 0..frames { rt.frame(FRAME); } }

    #[test]
    fn the_mic_sends_a_drop_that_swells_into_the_island_and_falls_back_out_of_it() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        crate::island_ui::scene(&mut s, None);
        let mut rt = mounted(s);
        let (pill, card) = (at(&rt, "island").expect("a pill"), at(&rt, "composer-card").expect("the card"));
        rt.click("voice");
        run(&mut rt, 4);
        assert!(at(&rt, "voice-drop").is_some(), "the drop is in the air");
        assert!(at(&rt, "island-voice").is_none(), "and the island waits for it");
        run(&mut rt, 60);
        let face = at(&rt, "island").expect("the island");
        assert!((face[3] - 46.0).abs() < 1.0 && face[2] > 300.0, "it is dictation's face: {face:?}");
        assert!((face[1] + face[3] - pill[1] - pill[3]).abs() < 1.0, "on the same foot");
        assert_eq!(at(&rt, "composer-card"), Some(card), "and the prompt has not moved");
        assert!(at(&rt, "voice-drop").is_none(), "the drop is gone into it");
        let bubble = at(&rt, "island-bubble").expect("what the island said waits beside it");
        assert!((bubble[1] + bubble[3] / 2.0 - face[1] - face[3] / 2.0).abs() < 1.0, "at its middle: {bubble:?} {face:?}");
        rt.click("voice-cancel");
        for _ in 0..4 {
            rt.frame(FRAME);
            assert_eq!(at(&rt, "composer-card"), Some(card), "nor does it dip as the island lets go");
        }
        assert_eq!(rt.state.voice.phase(), DictationPhase::Idle);
        assert!(at(&rt, "voice-drop").is_some(), "it falls home");
        rt.pointer_move(5.0, 5.0); // Off the pill, which grows under a pointer.
        run(&mut rt, 90);
        let back = at(&rt, "island").expect("the pill again");
        assert!((back[3] - pill[3]).abs() < 1.0 && (back[2] - pill[2]).abs() < 2.0, "{back:?} is {pill:?}");
        assert!(at(&rt, "voice-drop").is_none());
    }

    #[test]
    fn where_the_island_had_nothing_to_say_its_row_closes_under_a_still_prompt() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        let mut rt = mounted(s);
        let card = at(&rt, "composer-card").expect("the card");
        for press in ["voice", "voice-cancel"] {
            rt.click(press);
            for frame in 0..60 {
                rt.frame(FRAME);
                let now = at(&rt, "composer-card").expect("the card");
                assert!((now[1] - card[1]).abs() < 0.5, "{press}, frame {frame}: {now:?} is {card:?}");
            }
            assert_eq!(at(&rt, "island-voice").is_some(), press == "voice");
        }
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("island-row") || e.exiting));
    }

    #[test]
    fn finish_settles_the_bars_and_the_answer_ends_it() {
        let mut s = State::new();
        scene_base(&mut s, false);
        let mut rt = mounted(s);
        rt.click("voice");
        run(&mut rt, 60);
        assert!(rt.state.voice.bars.len() > 4, "it hears");
        rt.click("voice-finish");
        // No server listens here, and how soon it says so is the machine's business: the answer is the test's to give.
        let (answer, rx) = std::sync::mpsc::channel();
        rt.state.voice.active.as_mut().expect("on its way").rx = Some(rx);
        run(&mut rt, 3);
        assert_eq!(rt.state.voice.phase(), DictationPhase::Transcribing);
        assert!(at(&rt, "voice-working").is_some(), "a spinner takes the place of Finish");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("voice-finish") && !e.exiting), "which is on its way out");
        answer.send(Err("No provider".to_string())).expect("it is waiting");
        run(&mut rt, 60);
        assert!(!rt.state.voice.speaking());
        assert!(at(&rt, "island-voice").is_none());
    }

    #[test]
    fn the_start_screen_has_a_mic_and_the_island_floats_over_its_examples() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        let mut rt = mounted(s);
        let card = at(&rt, "composer-card").expect("the start card");
        rt.click("voice");
        run(&mut rt, 60);
        let face = at(&rt, "island-voice").expect("the face");
        assert!(face[1] + face[3] <= card[1], "above the card");
        assert_eq!(at(&rt, "composer-card"), Some(card));
        rt.click("voice-cancel");
        run(&mut rt, 60);
        assert!(at(&rt, "island").is_none(), "nothing else has anything to say there");
    }

    #[test]
    fn with_reduced_motion_the_face_is_simply_there() {
        let mut s = State::new();
        crate::island_ui::scene(&mut s, None);
        s.reduced = true;
        let mut rt = mounted(s);
        rt.set_system_reduced_motion(true);
        rt.click("voice");
        run(&mut rt, 4);
        assert!(at(&rt, "voice-drop").is_none() && at(&rt, "island-voice").is_some());
        rt.click("voice-cancel");
        run(&mut rt, 4);
        assert!(at(&rt, "voice-drop").is_none());
    }

    #[test]
    fn mode_is_configured_only_with_its_fields() {
        assert_eq!(mode_of(None, "", "", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "", "whisper-1", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "https://api.openai.com/v1", "whisper-1", "", VoiceMode::Toggle), Some(VoiceMode::Toggle));
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "relative.bin", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "/models/base.bin", VoiceMode::Hold), Some(VoiceMode::Hold));
    }

    #[test]
    fn speaking_needs_the_openai_provider_an_endpoint_and_a_speak_model() {
        let mut values = crate::settings_ui::sample_draft().values;
        assert!(!speaks(&values));
        values.voice_provider = Some(VoiceProvider::OpenaiCompatible);
        values.voice_endpoint = "https://api.openai.com/v1".into();
        assert!(!speaks(&values), "no speak model, no reading");
        values.voice_speak_model = "tts-1".into();
        assert!(speaks(&values));
        values.voice_provider = Some(VoiceProvider::WhisperCli);
        assert!(!speaks(&values), "reading aloud is the OpenAI-compatible provider's");
        values.voice_provider = Some(VoiceProvider::OpenaiCompatible);
        values.voice_endpoint.clear();
        assert!(!speaks(&values));
    }

    #[test]
    fn an_old_readings_answer_is_dropped_and_a_new_one_replaces_it() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.voice.fake = true;
        s.base = Some("http://127.0.0.1:1".into());
        let mut tx = Tx::default();
        // A reading whose worker answers with an older serial: the answer is not queued for the current one.
        s.voice.reading = Some(Reading::staged("u1", None));
        {
            let reading = s.voice.reading.as_ref().expect("reading");
            reading.send(u64::MAX - 1, Ok(vec![1, 2, 3]));
        }
        assert!(!poll(&mut s, &mut tx), "the current reading is not done and the old serial changes nothing");
        assert!(s.voice.reading.is_some(), "still reading");
        // A new reading replaces the old one and bumps the serial; stopping clears it at once.
        stop_reading(&mut s);
        s.voice.read_serial = 4;
        toggle_reading(&mut s, "u1", "Hello there.");
        assert!(s.voice.reading.is_some(), "a fake reading starts");
        toggle_reading(&mut s, "u1", "Hello there.");
        assert!(s.voice.reading.is_none(), "a second press on the same reply stops it");
        toggle_reading(&mut s, "u1", "Hello there.");
        toggle_reading(&mut s, "u2", "Another reply.");
        assert_eq!(s.voice.reading.as_ref().map(|r| r.turn.as_str()), Some("u2"), "another reply replaces the reading");
        // A changed chat stops the reading.
        stop_reading_for_chat(&mut s);
        assert!(s.voice.reading.is_some(), "the same chat keeps reading");
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "other-chat", serde_json::json!({"chatId":"other-chat"})));
        stop_reading_for_chat(&mut s);
        assert!(s.voice.reading.is_none(), "a chat switch stops it");
    }
}
