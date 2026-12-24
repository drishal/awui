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
use awui_view::voice::{DictationPhase, DictationStep, dictate_escape, dictate_press, dictate_release, insert_voice, voice_elapsed};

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
}

impl Default for VoiceState {
    fn default() -> Self { Self { active: None, mode: None, language: String::new(), provider_select: Default::default(), can_write: true, chord_held: false, pointer_held: false, fake: false } }
}

impl VoiceState {
    pub fn phase(&self) -> DictationPhase { self.active.as_ref().map_or(DictationPhase::Idle, |a| a.phase) }
    pub fn recording(&self) -> bool { self.phase() == DictationPhase::Recording }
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
    let mut changed = false;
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
            tx.wake_after(Duration::from_millis(200));
        }
    }
    let Some(active) = s.voice.active.as_ref() else { return changed };
    if active.phase != DictationPhase::Transcribing { return changed; }
    let Some(rx) = active.rx.as_ref() else { return changed };
    match rx.try_recv() {
        Ok(result) => {
            let draft = s.voice.active.take().and_then(|active| active.draft);
            changed = true;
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
        Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(Duration::from_millis(50)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.voice.active = None;
            changed = true;
            s.toasts.push("dictation", "The transcription was cancelled", crate::toasts::Kind::Warn, s.now);
        }
    }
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
    let color = if recording { t.danger } else { t.muted };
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

/// The recording strip: dot, "Listening…" or "Transcribing…", the mono elapsed label, and Cancel.
/// It arrives on the spring and leaves quick; the dot pulses with the working pulse (off under reduced motion).
pub fn strip(s: &State) -> Option<El> {
    let phase = s.voice.phase();
    if phase != DictationPhase::Recording && phase != DictationPhase::Transcribing { return None; }
    let t = &s.theme;
    let recording = phase == DictationPhase::Recording;
    let words = if recording { "Listening…" } else { "Transcribing…" };
    let mut pill = row()
        .key("composer-voice-strip")
        .w_fit()
        .min_h(32.0)
        .pl(12.0)
        .pr(6.0) // the X's own box carries the rest of the 12 px, as the web's `margin-inline-end: -6px` does
        .gap(8.0)
        .center_y()
        .radius(16.0)
        .fill(t.surface_2)
        .role("status")
        .label(words);
    if recording {
        let dot = el().key("composer-voice-dot").size(6.0, 6.0).radius(3.0).fill(t.danger);
        pill = pill.child(if s.reduced { dot } else { dot.looping(crate::pulse()) });
    } else {
        pill = pill.child(crate::chat_ui::spinner(s, "composer-voice-spin", 16.0, t.text_2));
    }
    pill = pill.child(text(words.to_string()).font(theme::small()).color(t.text_2).truncate().min_w(0.0));
    if recording {
        pill = pill.child(text(s.voice.elapsed()).font(theme::mono()).color(t.text_2));
    }
    let close = icon_button("voice-cancel", icons::X, "Cancel dictation", t.muted, t).size(32.0, 32.0).on_press(|s: &mut State| cancel(s));
    let pill = pill.child(close);
    Some(
        el()
            .key("composer-voice-slot")
            .w_full()
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
            .transition_opacity_motion(theme::ENTER, theme::LEAVE)
            .child(pill.mb(2.0).mt(6.0)),
    )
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

/// `composer-voice-recording`: a fake capture running in the composer, elapsed shown.
pub fn scene_recording(s: &mut State) {
    scene_base(s, false);
    let started_at = Instant::now().checked_sub(Duration::from_secs(7)).unwrap_or_else(Instant::now);
    s.voice.active = Some(Active { phase: DictationPhase::Recording, started_at, recorder: None, rx: None, draft: None });
}

/// `composer-voice-transcribing`: the upload in flight, the strip's spinner and "Transcribing…".
pub fn scene_transcribing(s: &mut State, light: bool) {
    scene_base(s, light);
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

    #[test]
    fn mode_is_configured_only_with_its_fields() {
        assert_eq!(mode_of(None, "", "", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "", "whisper-1", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "https://api.openai.com/v1", "whisper-1", "", VoiceMode::Toggle), Some(VoiceMode::Toggle));
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "relative.bin", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "/models/base.bin", VoiceMode::Hold), Some(VoiceMode::Hold));
    }
}
