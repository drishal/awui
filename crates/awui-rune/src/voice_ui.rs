//! Voice dictation in Rune (`voice-input-design.md` sections 7, 8 and 10): the composer's mic
//! button and recording strip, the capture state machine over `voice_capture`, the upload through
//! `awui_client::Client::transcribe_voice`, the caret insertion, the Mod+Shift+D chord, and the
//! Settings → Voice rows. Wording, mode rules, time label and insertion come from `awui_view::voice`
//! and match `src/web/voice.ts` and `Dictation.tsx`; the button and strip reuse the composer's
//! `ui::icon_button` size and radius, `theme::SPRING_ANIM`, `pulse()` and the surface tokens.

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
    pub started_at: f64,
    pub recorder: Option<Recorder>,
    pub duration_ms: u32,
    pub rx: Option<std::sync::mpsc::Receiver<Result<awui_api::VoiceTranscript, String>>>,
}

/// The voice state Rune keeps beside the composer's send bookkeeping.
pub struct VoiceState {
    pub active: Option<Active>,
    /// The server's `voiceMode` from bootstrap: `None` because no provider is configured, or because
    /// a limited session has no `chat.write` grant. The web hides the button in that case.
    pub mode: Option<VoiceMode>,
    /// The provider, language and key flag last read from Settings or bootstrap, so the request's
    /// `language` matches the saved setting and the mode row reflects the draft. The key never lands here.
    pub language: String,
    pub provider: Option<VoiceProvider>,
    pub has_key: bool,
    /// The Settings → Voice provider select's open state.
    pub provider_select: rune_kit::SelectState,
    /// Whether this session may write a chat (`grants` is empty or includes `chat.write`), as the web gates the mic.
    pub can_write: bool,
    /// A fake recorder for scenes and tests (never a real mic).
    pub fake: bool,
}

impl Default for VoiceState {
    fn default() -> Self { Self { active: None, mode: None, language: String::new(), provider: None, has_key: false, provider_select: Default::default(), can_write: true, fake: false } }
}

impl VoiceState {
    pub fn phase(&self) -> DictationPhase { self.active.as_ref().map_or(DictationPhase::Idle, |a| a.phase) }
    pub fn recording(&self) -> bool { self.phase() == DictationPhase::Recording }
    /// A live recording's elapsed label (`0:07`), capped at five minutes.
    pub fn elapsed(&self, now: f64) -> String {
        match &self.active {
            Some(active) if active.phase == DictationPhase::Recording => voice_elapsed(((now - active.started_at) * 1000.0).max(0.0)),
            _ => voice_elapsed(0.0),
        }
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
    s.voice.provider = values.voice_provider;
    s.voice.has_key = values.has_voice_key;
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

/// The window-wide key-release hook (`App::on_key_up_capture`): releasing the chord after a hold
/// stops the capture. Returns false so the release reaches the elements too.
pub fn key_up(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if is_dictate(ev) || (s.voice.recording() && s.voice.mode == Some(VoiceMode::Hold)) { release(s); }
    false
}

/// The global key handler's dictation leg: Mod+Shift+D starts or stops when no dialog owns it.
pub fn key_down(s: &mut State, ev: &KeyEvent) -> bool {
    if s.settings.open || s.palette_open || !is_dictate(ev) { return false; }
    // A key repeat of a held chord must not start a second capture or stop the first.
    if s.voice.phase() == DictationPhase::Idle || s.voice.mode == Some(VoiceMode::Toggle) { press(s); }
    true
}

/// Start a capture: the fake recorder for scenes/tests, otherwise cpal on its own thread.
pub fn start(s: &mut State) {
    if s.voice.active.is_some() { return; }
    let recorder = if s.voice.fake { Recorder::fake() } else { Recorder::start() };
    s.voice.active = Some(Active { phase: DictationPhase::Recording, started_at: now_ms(s), recorder: Some(recorder), duration_ms: 0, rx: None });
}

/// Stop the capture and upload the WAV; an empty or failed capture becomes a toast and returns to idle.
pub fn stop(s: &mut State) {
    let Some(active) = s.voice.active.as_ref() else { return };
    if active.phase != DictationPhase::Recording { return; }
    let now = now_ms(s);
    let elapsed = ((now - active.started_at) * 1000.0).round().clamp(1.0, LIMIT_MS as f64) as u32;
    let Some(active) = s.voice.active.as_mut() else { return };
    let Some(recorder) = active.recorder.take() else { return };
    let wav = match recorder.stop() {
        Ok(bytes) => bytes,
        Err(error) => {
            let message = error.message();
            s.voice.active = None;
            s.toasts.push("dictation", &message, crate::toasts::Kind::Warn, s.now);
            return;
        }
    };
    let duration = if active.duration_ms == 0 { elapsed } else { active.duration_ms };
    active.phase = DictationPhase::Transcribing;
    active.duration_ms = duration;
    let language = if s.voice.language.trim().is_empty() || s.voice.language == "auto" { None } else { Some(s.voice.language.clone()) };
    let Some(client) = crate::metadata_client(s) else {
        s.voice.active = None;
        s.toasts.push("dictation", "Could not reach the awui server", crate::toasts::Kind::Warn, s.now);
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(active) = s.voice.active.as_mut() { active.rx = Some(rx); }
    std::thread::spawn(move || {
        let result = client.transcribe_voice(&wav, "audio/wav", Some(duration), language.as_deref()).map_err(|error| error.to_string());
        let _ = tx.send(result);
    });
}

/// Stop and discard: the device is released and no upload starts.
pub fn cancel(s: &mut State) {
    let Some(active) = s.voice.active.take() else { return };
    if let Some(recorder) = active.recorder { recorder.cancel(); }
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
    // The recording strip's elapsed clock: a recording asks for a frame until it stops or hits the cap.
    if s.voice.recording() {
        let elapsed = s.voice.active.as_ref().map(|a| ((now_ms(s) - a.started_at) * 1000.0).max(0.0)).unwrap_or(0.0);
        if elapsed >= LIMIT_MS as f64 { stop(s); changed = true; }
        else { tx.wake_after(std::time::Duration::from_millis(200)); }
    }
    let Some(active) = s.voice.active.as_ref() else { return changed };
    if active.phase != DictationPhase::Transcribing { return changed; }
    let Some(rx) = active.rx.as_ref() else { return changed };
    match rx.try_recv() {
        Ok(result) => {
            s.voice.active = None;
            changed = true;
            match result {
                Ok(transcript) => {
                    let spoken = transcript.text.trim().to_string();
                    if spoken.is_empty() {
                        s.toasts.push("dictation", "No speech was transcribed", crate::toasts::Kind::Warn, s.now);
                    } else {
                        apply_transcript(s, &spoken);
                    }
                }
                Err(error) => s.toasts.push("dictation", &error, crate::toasts::Kind::Warn, s.now),
            }
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => tx.wake_after(std::time::Duration::from_millis(16)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.voice.active = None;
            changed = true;
            s.toasts.push("dictation", "The transcription was cancelled", crate::toasts::Kind::Warn, s.now);
        }
    }
    changed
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

/// Wall-clock milliseconds the recording's start and cap use (the app clock in a live window, the wall clock in tests).
fn now_ms(s: &State) -> f64 { if s.now > 0.0 { s.now * 1000.0 } else { crate::wall_ms() } }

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
    let button = if phase == DictationPhase::Transcribing {
        // The web replaces the mic glyph with a 16 px spinner while the upload runs; nothing shifts.
        let busy = el()
            .key("voice")
            .role("button")
            .label(label)
            .description(format!("{title} ({chord})"))
            .focusable(true)
            .aria_disabled(true)
            .size(28.0, 28.0)
            .radius(8.0)
            .hover(t.hover())
            .press_scale(theme::PILL_PRESS)
            .press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
            .center()
            .child(crate::chat_ui::spinner(s, "voice-busy", 16.0, color));
        crate::ripple::on(busy, "voice", 8.0, t.text, 0.14)
    } else {
        icon_button("voice", icons::MIC, label, color, t)
            .description(format!("{title} ({chord})"))
            .checked(recording)
            // Press-scale and spring come from `ui::icon_button`; hold starts on press and stops on
            // release, toggle runs its own press/release rule, so mouse and keyboard both work.
            .on_press(move |s: &mut State| {
                if hold { start(s); } else { press(s); }
            })
            .on_pressing_change(move |s: &mut State, held, _tx| {
                if hold && !held && s.voice.recording() { stop(s); }
            })
    };
    Some(button)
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
        .px(12.0)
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
        pill = pill.child(text(s.voice.elapsed(s.now)).font(theme::mono()).color(t.text_2));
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
                s.voice.provider = chosen;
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
            if s.voice.mode.is_some() {
            s.voice.mode = Some(if i == 1 { VoiceMode::Toggle } else { VoiceMode::Hold });
        }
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
    let mut active = Active { phase: DictationPhase::Recording, started_at: 0.0, recorder: None, duration_ms: 0, rx: None };
    active.started_at = s.now - 7.0;
    s.voice.active = Some(active);
}

/// `composer-voice-transcribing`: the upload in flight, the strip's spinner and "Transcribing…".
pub fn scene_transcribing(s: &mut State, light: bool) {
    scene_base(s, light);
    s.voice.active = Some(Active { phase: DictationPhase::Transcribing, started_at: 0.0, recorder: None, duration_ms: 7_800, rx: None });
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
        // A repeat of the same chord does not stop the capture under toggle either.
        assert!(key_down(&mut s, &chord));
        assert!(!s.voice.recording(), "a second press stops it");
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
    fn mode_is_configured_only_with_its_fields() {
        assert_eq!(mode_of(None, "", "", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "", "whisper-1", "", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::OpenaiCompatible), "https://api.openai.com/v1", "whisper-1", "", VoiceMode::Toggle), Some(VoiceMode::Toggle));
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "relative.bin", VoiceMode::Hold), None);
        assert_eq!(mode_of(Some(VoiceProvider::WhisperCli), "", "", "/models/base.bin", VoiceMode::Hold), Some(VoiceMode::Hold));
    }
}
