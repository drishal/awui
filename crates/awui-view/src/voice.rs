//! Dictation's pure helpers, ported from `src/web/voice.ts`: the capped elapsed-time
//! label, insertion at the caret without losing text on either side, the microphone error
//! words, and the hold/toggle press rule the web's `useDictation` applies.

use awui_api::VoiceMode;

use crate::strings::{is_js_whitespace, trim_js, utf16_len, utf16_slice};

/// The longest recording the server accepts, in seconds (`VOICE_MAX_SECONDS`).
pub const VOICE_MAX_SECONDS: u32 = 300;

/// `voiceElapsed`: `m:ss`, capped at five minutes, never negative or fractional.
pub fn voice_elapsed(ms: f64) -> String {
    let seconds = ((ms.max(0.0) / 1000.0).floor() as u32).min(VOICE_MAX_SECONDS);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Where a dictation insert lands: the new draft text and the caret after the transcript, both
/// offsets in UTF-16 code units as the web's textarea reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inserted { pub text: String, pub caret: usize }

fn starts_with_closing(text: &str) -> bool { text.chars().next().is_some_and(|c| ",.;:!?…)]}".contains(c)) }
fn starts_with_break_or_closing(text: &str) -> bool { text.chars().next().is_some_and(|c| is_js_whitespace(c) || ",.;:!?…)]}".contains(c)) }
fn ends_with_space(text: &str) -> bool { text.chars().next_back().is_some_and(is_js_whitespace) }

/// `insertVoice`: put the trimmed transcript at the caret with spacing where either side needs it.
/// Selection is not replaced; text before and after the caret stays.
pub fn insert_voice(draft: &str, caret: usize, transcript: &str) -> Inserted {
    let caret = caret.min(utf16_len(draft));
    let before = utf16_slice(draft, 0, caret);
    let after = utf16_slice(draft, caret, utf16_len(draft));
    let spoken = trim_js(transcript);
    let left = if !before.is_empty() && !ends_with_space(&before) && !starts_with_closing(&spoken) { " " } else { "" };
    let right = if !after.is_empty() && !starts_with_break_or_closing(&after) { " " } else { "" };
    let text = format!("{before}{left}{spoken}{right}{after}");
    let caret = utf16_len(&before) + utf16_len(left) + utf16_len(&spoken);
    Inserted { text, caret }
}

/// `microphoneError`: the words a failed capture shows, selected by the error's name.
pub fn microphone_error(name: Option<&str>) -> &'static str {
    match name {
        Some("NotAllowedError") => "Microphone permission was denied",
        Some("NotFoundError") => "No microphone was found",
        Some("NotReadableError") => "The microphone is in use or unavailable",
        _ => "Could not record from the microphone",
    }
}

/// Quieter than this is silence, and this much louder fills the bars (dBFS), as the web's `soundLevel` has them.
const FLOOR_DB: f32 = -50.0;
const SPAN_DB: f32 = 38.0;

/// `soundLevel`: how loud a moment of sound is, 0 to 1, as an ear would rank it.
pub fn sound_level(samples: &[i16]) -> f32 {
    let sum: f64 = samples.iter().map(|sample| (f64::from(*sample) / f64::from(i16::MAX)).powi(2)).sum();
    if sum == 0.0 { return 0.0; }
    let db = 10.0 * (sum / samples.len() as f64).log10() as f32;
    ((db - FLOOR_DB) / SPAN_DB).clamp(0.0, 1.0)
}

/// `thinkingLevel`: while the words are being worked out the bars pass one swell along: bar `at` (0 to 1) after `ms`.
pub fn thinking_level(at: f32, ms: f64) -> f32 {
    let crest = ((ms / 1300.0) % 1.0) as f32 * 1.5 - 0.25;
    0.1 + 0.5 * (-((at - crest) / 0.13).powi(2)).exp()
}

/// The drop dictation travels in, at one moment of its way: where it is, which way it heads (radians), and how it is
/// stretched along that way and thinned across it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drop { pub x: f32, pub y: f32, pub turn: f32, pub long: f32, pub thin: f32 }

/// How long the drop is on its way, in seconds (the web's `FLIGHT_MS`).
pub const FLIGHT: f64 = 0.32;

/// One frame of `dropFrames`, `time` from 0 to 1: rising it goes up first and bends into the island's end, and falling
/// is the same way back.
pub fn drop_at(from: (f32, f32), to: (f32, f32), rise: bool, time: f32) -> Drop {
    let bend = if rise { (from.0, to.1) } else { (to.0, from.1) };
    // It hangs on to where it leaves, and is still moving as it arrives: something catches it there.
    let at = time * time * (2.2 - 1.2 * time);
    let speed = (4.4 * time - 3.6 * time * time) / 1.34;
    let (p, q) = (1.0 - at, at);
    let along = |a: f32, m: f32, b: f32| (p * p * a + 2.0 * p * q * m + q * q * b, 2.0 * p * (m - a) + 2.0 * q * (b - m));
    let ((x, dx), (y, dy)) = (along(from.0, bend.0, to.0), along(from.1, bend.1, to.1));
    Drop { x, y, turn: dy.atan2(dx), long: 1.0 + 0.75 * speed, thin: 1.0 - 0.3 * speed }
}

/// What one dictation input (a chord press or a button press) does at the current phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationStep { None, Start, Stop, Cancel }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationPhase { Idle, Recording, Transcribing }

/// Pressing the chord or button: hold starts a capture and ignores repeats; toggle starts or
/// stops; nothing starts over a running upload.
pub fn dictate_press(mode: VoiceMode, phase: DictationPhase) -> DictationStep {
    match (phase, mode) {
        (DictationPhase::Idle, _) => DictationStep::Start,
        (DictationPhase::Recording, VoiceMode::Toggle) => DictationStep::Stop,
        (DictationPhase::Recording, VoiceMode::Hold) => DictationStep::None,
        (DictationPhase::Transcribing, _) => DictationStep::None,
    }
}

/// Releasing the chord or button: hold stops the capture; toggle does nothing.
pub fn dictate_release(mode: VoiceMode, phase: DictationPhase) -> DictationStep {
    if mode == VoiceMode::Hold && phase == DictationPhase::Recording { DictationStep::Stop } else { DictationStep::None }
}

/// Escape discards an active recording or cancels an upload; idle Escape keeps its other meaning.
pub fn dictate_escape(phase: DictationPhase) -> DictationStep {
    if phase == DictationPhase::Idle { DictationStep::None } else { DictationStep::Cancel }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_time_caps_at_five_minutes() {
        assert_eq!(voice_elapsed(-10.0), "0:00");
        assert_eq!(voice_elapsed(7_800.0), "0:07");
        assert_eq!(voice_elapsed(300_001.0), "5:00");
    }

    #[test]
    fn inserts_at_the_caret_and_keeps_both_sides() {
        assert_eq!(insert_voice("Check the inbox", 9, " shared "), Inserted { text: "Check the shared inbox".into(), caret: 16 });
        assert_eq!(insert_voice("Check this", 10, "!"), Inserted { text: "Check this!".into(), caret: 11 });
        assert_eq!(insert_voice("", 0, "hello"), Inserted { text: "hello".into(), caret: 5 });
        // UTF-16 carets and non-ASCII drafts stay intact.
        let draft = "Hi 😀 there";
        let caret = utf16_len("Hi 😀");
        let out = insert_voice(draft, caret, "friend");
        assert_eq!(out.text, "Hi 😀 friend there");
        assert_eq!(out.caret, utf16_len("Hi 😀 friend"));
    }

    #[test]
    fn the_bars_and_the_drop_are_the_webs() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01 * b.abs().max(1.0), "{a} is not {b}");
        // The web's own answers, from `voice.ts` and `voice-flight.ts`.
        near(sound_level(&[1638; 160]), 0.631);
        assert_eq!((sound_level(&[33; 160]), sound_level(&[0; 160]), sound_level(&[])), (0.0, 0.0, 0.0));
        near(thinking_level(0.25, 433.0), 0.6);
        near(thinking_level(0.9, 0.0), 0.1);
        for (rise, want) in [(true, [175.76, 641.04, -0.417, 1.7276, 0.709]), (false, [361.04, 695.76, -0.1944, 1.7276, 0.709])] {
            let drop = drop_at((114.0, 714.0), (500.0, 600.0), rise, 0.5);
            for (got, want) in [drop.x, drop.y, drop.turn, drop.long, drop.thin].into_iter().zip(want) { near(got, want); }
        }
    }

    #[test]
    fn hold_and_toggle_rules_match_the_web() {
        use DictationPhase::*;
        assert_eq!(dictate_press(VoiceMode::Hold, Idle), DictationStep::Start);
        assert_eq!(dictate_press(VoiceMode::Hold, Recording), DictationStep::None);
        assert_eq!(dictate_release(VoiceMode::Hold, Recording), DictationStep::Stop);
        assert_eq!(dictate_release(VoiceMode::Toggle, Recording), DictationStep::None);
        assert_eq!(dictate_press(VoiceMode::Toggle, Recording), DictationStep::Stop);
        assert_eq!(dictate_press(VoiceMode::Toggle, Idle), DictationStep::Start);
        assert_eq!(dictate_press(VoiceMode::Toggle, Transcribing), DictationStep::None);
        assert_eq!(dictate_escape(Idle), DictationStep::None);
        assert_eq!(dictate_escape(Recording), DictationStep::Cancel);
        assert_eq!(dictate_escape(Transcribing), DictationStep::Cancel);
    }

    #[test]
    fn microphone_errors_use_the_web_words() {
        assert_eq!(microphone_error(Some("NotAllowedError")), "Microphone permission was denied");
        assert_eq!(microphone_error(Some("NotFoundError")), "No microphone was found");
        assert_eq!(microphone_error(Some("NotReadableError")), "The microphone is in use or unavailable");
        assert_eq!(microphone_error(None), "Could not record from the microphone");
    }
}
