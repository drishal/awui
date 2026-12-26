//! Voice dictation with the system's recorder, shared dictation rules, and a worker upload.
//! The microphone is touched only by an explicitly chosen executable; tests supply a script on PATH.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use awui_client::VoiceMode;
use awui_view::voice::{DictationPhase, DictationStep, dictate_escape, dictate_press, insert_voice, voice_elapsed};

use crate::app::App;

pub const MAX_SECONDS: u32 = 300;

/// The three recorder CLIs write mono, 16 kHz samples to the one temporary path.
pub fn recorder_command(name: &str, file: &Path) -> Vec<String> {
    let file = file.to_string_lossy().into_owned();
    match name {
        "pw-record" => ["--rate", "16000", "--channels", "1", "--format", "s16"].into_iter().map(str::to_string).chain([file]).collect(),
        "parecord" => ["--rate=16000", "--channels=1", "--format=s16le", "--file-format=wav"].into_iter().map(str::to_string).chain([file]).collect(),
        "arecord" => ["-q", "-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "wav"].into_iter().map(str::to_string).chain([file]).collect(),
        _ => Vec::new(),
    }
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else { return false };
    if !metadata.is_file() { return false; }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

/// Search the injected PATH, never an absolute fallback that bypasses a test's recorder.
pub fn find_recorder(path: &OsStr) -> Option<(&'static str, PathBuf)> {
    for name in ["pw-record", "parecord", "arecord"] {
        for folder in std::env::split_paths(path) {
            let candidate = folder.join(name);
            if executable(&candidate) { return Some((name, candidate)); }
        }
    }
    None
}

/// Search the injected PATH for a WAV player, in the same order a recording finds its recorder.
pub fn find_player(path: &OsStr) -> Option<PathBuf> {
    for name in ["pw-play", "paplay", "aplay", "afplay"] {
        for folder in std::env::split_paths(path) {
            let candidate = folder.join(name);
            if executable(&candidate) { return Some(candidate); }
        }
    }
    None
}

/// One piece of a reading playing through an external player: the private folder holds the WAV
/// while the piece plays, and dropping the player kills the child and removes the folder.
pub struct Piece {
    directory: PathBuf,
    child: Option<Child>,
    finished: bool,
}

impl Piece {
    pub fn start(path: &OsStr, bytes: Vec<u8>) -> Result<Self, String> {
        let program = find_player(path).ok_or_else(|| "Install pw-play, paplay, aplay or afplay".to_string())?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("awui-tui-reading-{}-{serial}", std::process::id()));
        std::fs::create_dir(&directory).map_err(|error| format!("Could not create a private audio folder: {error}"))?;
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) = std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)) {
                let _ = std::fs::remove_dir_all(&directory);
                return Err(format!("Could not protect the audio folder: {error}"));
            }
        }
        let file = directory.join("reading.wav");
        if let Err(error) = std::fs::write(&file, repair_wav(bytes)) {
            let _ = std::fs::remove_dir_all(&directory);
            return Err(format!("Could not save the reading: {error}"));
        }
        let child = Command::new(&program).arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        match child {
            Ok(child) => Ok(Self { directory, child: Some(child), finished: false }),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&directory);
                Err(format!("Could not start {}: {error}", program.display()))
            }
        }
    }

    /// Whether the player exited (the piece ended, failed, or was killed).
    pub fn ended(&mut self) -> bool {
        if self.finished { return true; }
        if self.child.as_mut().is_some_and(|child| child.try_wait().ok().flatten().is_some()) {
            self.finished = true;
            self.cleanup();
            return true;
        }
        false
    }

    fn cleanup(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

impl Drop for Piece {
    fn drop(&mut self) { self.cleanup(); }
}

/// A reply being read aloud: pieces of its text, fetched one ahead (`Client::read_aloud`) and played one at a time.
pub struct Reading {
    pub chat_id: String,
    pub pieces: Receiver<Result<Vec<u8>, String>>,
    pub piece: Option<Piece>,
}

/// A recording is private to this process and is removed on every exit path.
pub struct Recorder {
    directory: PathBuf,
    pub file: PathBuf,
    child: Option<Child>,
    pub started_at: Instant,
}

impl Recorder {
    pub fn start(path: &OsStr) -> Result<Self, String> {
        let (name, program) = find_recorder(path).ok_or_else(|| "Install pw-record, parecord or arecord".to_string())?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("awui-tui-voice-{}-{serial}", std::process::id()));
        std::fs::create_dir(&directory).map_err(|error| format!("Could not create a private recording folder: {error}"))?;
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) = std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)) {
                let _ = std::fs::remove_dir_all(&directory);
                return Err(format!("Could not protect the recording folder: {error}"));
            }
        }
        let file = directory.join("dictation.wav");
        let child = Command::new(&program).args(recorder_command(name, &file)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        match child {
            Ok(child) => Ok(Self { directory, file, child: Some(child), started_at: Instant::now() }),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&directory);
                Err(format!("Could not start {}: {error}", program.display()))
            }
        }
    }

    /// Whether the capture reached the server's cap or its recorder exited by itself.
    pub fn ended(&mut self) -> bool {
        self.started_at.elapsed() >= Duration::from_secs(MAX_SECONDS.into()) || self.child.as_mut().is_some_and(|child| child.try_wait().ok().flatten().is_some())
    }

    /// Stop in the worker: ALSA and PipeWire write their sizes on SIGINT, and a wedged recorder is killed.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        let Some(mut child) = self.child.take() else { return Err("The recorder is not running".into()) };
        if child.try_wait().map_err(|error| error.to_string())?.is_none() {
            awui_core::process::interrupt(child.id());
            let deadline = Instant::now() + Duration::from_secs(2);
            let ended = loop {
                match child.try_wait() {
                    Ok(Some(_)) => break true,
                    Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                    Ok(None) => break false,
                    Err(error) => return Err(format!("Could not stop the recorder: {error}")),
                }
            };
            if !ended {
                child.kill().map_err(|error| format!("Could not kill the recorder: {error}"))?;
                child.wait().map_err(|error| format!("Could not reap the recorder: {error}"))?;
            }
        }
        let bytes = std::fs::read(&self.file).map_err(|_| "Nothing was recorded. Check the microphone.".to_string())?;
        self.cleanup();
        Ok(repair_wav(bytes))
    }

    fn cleanup(&mut self) { let _ = std::fs::remove_dir_all(&self.directory); }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        // A quit, cancellation, spawn error or completed upload must not leave speech on disk.
        self.cleanup();
    }
}

fn chunk_size(bytes: &[u8], at: usize) -> Option<u32> { bytes.get(at..at + 4).map(|part| u32::from_le_bytes(part.try_into().expect("four bytes"))) }
fn put_size(bytes: &mut [u8], at: usize, size: usize) { if let Some(part) = bytes.get_mut(at..at + 4) { part.copy_from_slice(&(size.min(u32::MAX as usize) as u32).to_le_bytes()); } }

/// A signal can end a recorder before it patches RIFF's two lengths; preserve a valid file unchanged.
pub fn repair_wav(mut bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" { return bytes; }
    let riff_at = 4;
    let riff = chunk_size(&bytes, riff_at).unwrap_or(0) as usize;
    let expected_riff = bytes.len().saturating_sub(8);
    let mut at = 12;
    let mut data = None;
    while let Some(header) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes(header[4..8].try_into().expect("four bytes")) as usize;
        let content = at + 8;
        if &header[..4] == b"data" { data = Some((at + 4, content)); break; }
        let Some(next) = content.checked_add(size).and_then(|end| end.checked_add(size % 2)) else { break };
        if next > bytes.len() { break; }
        at = next;
    }
    let mut changed = riff == 0 || riff == u32::MAX as usize || riff > expected_riff;
    if let Some((size_at, content)) = data {
        let expected = bytes.len().saturating_sub(content);
        let size = chunk_size(&bytes, size_at).unwrap_or(0) as usize;
        if size == 0 || size == u32::MAX as usize || size > expected {
            put_size(&mut bytes, size_at, expected);
            changed = true;
        }
    }
    if changed { put_size(&mut bytes, riff_at, expected_riff); }
    bytes
}

/// Available modes stay on the server; a terminal only ever uses toggle because it has no key release.
pub struct State {
    pub active: Option<Active>,
    pub path: std::ffi::OsString,
    pub language: String,
    /// The reply being read aloud, if any.
    pub reading: Option<Reading>,
}

pub struct Active {
    pub phase: DictationPhase,
    pub started_at: Instant,
    pub recorder: Option<Recorder>,
    pub receiver: Option<Receiver<Result<awui_client::VoiceTranscript, String>>>,
    pub chat_id: String,
}

impl Default for State {
    fn default() -> Self { Self { active: None, path: std::env::var_os("PATH").unwrap_or_default(), language: String::new(), reading: None } }
}

impl State {
    pub fn phase(&self) -> DictationPhase { self.active.as_ref().map_or(DictationPhase::Idle, |active| active.phase) }
    pub fn recording(&self) -> bool { self.phase() == DictationPhase::Recording }
}

pub fn mode(app: &App) -> Option<VoiceMode> { app.boot.as_ref().and_then(|boot| boot.voice_mode) }

pub fn availability(app: &App) -> Option<String> {
    if mode(app).is_none() { return Some("Voice is off in Settings".into()); }
    if find_recorder(&app.voice.path).is_none() { Some("Install pw-record, parecord or arecord".into()) } else { None }
}

// ---- read aloud --------------------------------------------------------------

/// Whether the server has a speech model and this session may write the chat (`voiceSpeak` + `chat.write`).
pub fn speaks(app: &App) -> bool {
    let Some(boot) = app.boot.as_ref() else { return false };
    boot.voice_speak == Some(true) && boot.grants.as_ref().is_none_or(|grants| grants.iter().any(|grant| grant == "chat.write"))
}

/// Why reading the last reply is unavailable now, or `None` when the palette may run it.
pub fn read_availability(app: &App) -> Option<String> {
    if !speaks(app) { return Some("Reading aloud is off in Settings".into()); }
    if crate::conversation_ops::last_done(app).is_none() { return Some("No finished reply to read".into()); }
    if find_player(&app.voice.path).is_none() && app.voice.reading.is_none() { Some("Install pw-play, paplay, aplay or afplay".into()) } else { None }
}

/// The palette's "Read the last reply aloud" / "Stop reading" toggle.
pub fn toggle_read(app: &mut App) {
    if app.voice.reading.is_some() { stop_reading(app); return; }
    if let Some(reason) = read_availability(app) { app.notice = reason; return; }
    let Some(answer) = crate::conversation_ops::last_done(app).and_then(|turn| turn.answer.as_ref()) else { return };
    let pieces = awui_view::read_aloud::speech_chunks_default(&awui_view::read_aloud::speech_text(&answer.text));
    let Some(chat_id) = app.session.as_ref().map(|session| session.chat_id.clone()) else { return };
    if pieces.is_empty() { return; }
    app.voice.reading = Some(Reading { chat_id, pieces: app.client.read_aloud(pieces), piece: None });
    app.notice.clear();
}

/// Stop the reading at once: its player is killed, its private file removed, and its worker asks for no more.
pub fn stop_reading(app: &mut App) { app.voice.reading = None; }

/// A read stops when the open chat changes, closes, or a prompt is sent.
pub fn stop_reading_for_chat(app: &mut App) {
    let current = app.session.as_ref().map(|session| session.chat_id.clone());
    let stale = app.voice.reading.as_ref().is_some_and(|reading| Some(&reading.chat_id) != current.as_ref());
    if stale { stop_reading(app); }
}

/// Keep one piece playing. `true` when the reading ended, which is all of it the screen draws.
pub fn tick_read(app: &mut App) -> bool {
    let Some(reading) = app.voice.reading.as_mut() else { return false };
    if reading.piece.as_mut().is_some_and(|piece| !piece.ended()) { return false; }
    reading.piece = None;
    let failure = match reading.pieces.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => None,
        Ok(audio) => match audio.and_then(|bytes| Piece::start(&app.voice.path, bytes)) {
            Ok(piece) => { reading.piece = Some(piece); return false; }
            Err(error) => Some(error),
        },
    };
    stop_reading(app);
    if let Some(failure) = failure { app.notice = failure; }
    true
}

pub fn press(app: &mut App) {
    if let Some(reason) = availability(app) {
        if app.voice.active.is_none() { app.notice = reason; return; }
    }
    match dictate_press(VoiceMode::Toggle, app.voice.phase()) {
        DictationStep::Start => start(app),
        DictationStep::Stop => stop(app),
        _ => {}
    }
}

fn start(app: &mut App) {
    // The microphone would hear it.
    stop_reading(app);
    match Recorder::start(&app.voice.path) {
        Ok(recorder) => {
            let started_at = recorder.started_at;
            app.voice.active = Some(Active { phase: DictationPhase::Recording, started_at, recorder: Some(recorder), receiver: None, chat_id: app.session.as_ref().map_or_else(|| app.tab_id.clone(), |session| session.chat_id.clone()) });
            app.notice.clear();
        }
        Err(error) => app.notice = error,
    }
}

fn stop(app: &mut App) {
    let Some(active) = app.voice.active.as_mut() else { return };
    let Some(recorder) = active.recorder.take() else { return };
    let duration = (active.started_at.elapsed().as_millis() as u32).clamp(1, MAX_SECONDS * 1000);
    let client = app.client.clone();
    let language = Some(app.voice.language.trim()).filter(|language| !language.is_empty() && *language != "auto").map(str::to_string);
    let (sender, receiver) = std::sync::mpsc::channel();
    active.phase = DictationPhase::Transcribing;
    active.receiver = Some(receiver);
    std::thread::spawn(move || {
        let result = recorder.finish().and_then(|wav| client.transcribe_voice(&wav, "audio/wav", Some(duration), language.as_deref()).map_err(|error| error.to_string()));
        let _ = sender.send(result);
    });
}

pub fn escape(app: &mut App) -> bool {
    if dictate_escape(app.voice.phase()) != DictationStep::Cancel { return false; }
    // Nobody wants the file, so the recorder is killed and not asked to finish it: this is the drawing thread.
    app.voice.active = None;
    true
}

/// Apply one completed upload only to the chat that was open when recording started.
/// True when it changed anything on screen.
pub fn tick(app: &mut App) -> bool {
    if app.voice.active.as_mut().is_some_and(|active| active.phase == DictationPhase::Recording && active.recorder.as_mut().is_some_and(Recorder::ended)) { stop(app); return true; }
    let Some(active) = app.voice.active.as_ref().filter(|active| active.phase == DictationPhase::Transcribing) else { return false };
    let Some(receiver) = &active.receiver else { return false };
    let result = match receiver.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The transcription worker stopped without an answer".into()),
    };
    let Some(active) = app.voice.active.take() else { return false };
    match result {
        Ok(transcript) if !transcript.text.trim().is_empty() => {
            if app.session.as_ref().is_some_and(|session| session.chat_id == active.chat_id) {
                insert(app, &transcript.text);
            } else if let Some(live) = app.live.values_mut().find(|live| live.session.chat_id == active.chat_id) {
                let draft = awui_view::voice::insert_voice(&live.composer.draft.text, live.composer.caret(), &transcript.text);
                live.composer.set_text(draft.text);
                live.composer.draft.cursor = awui_view::strings::utf16_to_byte(&live.composer.draft.text, draft.caret);
            } else {
                app.notice = "The chat for this dictation was closed; the words were discarded".into();
            }
        }
        Ok(_) => app.notice = "No speech was transcribed".into(),
        Err(error) => app.notice = error,
    }
    true
}

fn insert(app: &mut App, words: &str) {
    let inserted = insert_voice(&app.composer.draft.text, app.composer.caret(), words);
    app.composer.set_text(inserted.text);
    app.composer.draft.cursor = awui_view::strings::utf16_to_byte(&app.composer.draft.text, inserted.caret);
}

/// The composer status uses its normal text inset and only the theme's danger/muted colours.
pub fn status(app: &App) -> Option<(String, crate::theme::Role)> {
    match app.voice.phase() {
        DictationPhase::Idle => app.voice.reading.is_some().then(|| ("Reading aloud".into(), crate::theme::Role::Accent)),
        DictationPhase::Recording => app.voice.active.as_ref().map(|active| (format!("● rec {} · Enter stops · Esc discards", voice_elapsed(active.started_at.elapsed().as_secs_f64() * 1000.0)), crate::theme::Role::Danger)),
        DictationPhase::Transcribing => Some(("Transcribing…".into(), crate::theme::Role::Muted)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(script: &str) -> (PathBuf, std::ffi::OsString) {
        let directory = std::env::temp_dir().join(format!("awui-tui-voice-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&directory).unwrap();
        let program = directory.join("pw-record");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        (directory.clone(), directory.into_os_string())
    }

    /// Another test's child can hold the new script open for a moment between its fork and its exec ("Text file busy").
    fn started(path: &OsStr) -> Recorder {
        let from = Instant::now();
        loop {
            match Recorder::start(path) {
                Err(error) if error.contains("os error 26") && from.elapsed() < Duration::from_secs(10) => std::thread::yield_now(),
                result => return result.unwrap(),
            }
        }
    }

    #[test]
    fn commands_and_path_precedence_select_the_system_format() {
        assert_eq!(recorder_command("pw-record", Path::new("a.wav")), ["--rate", "16000", "--channels", "1", "--format", "s16", "a.wav"]);
        assert_eq!(recorder_command("parecord", Path::new("a.wav")), ["--rate=16000", "--channels=1", "--format=s16le", "--file-format=wav", "a.wav"]);
        assert_eq!(recorder_command("arecord", Path::new("a.wav")), ["-q", "-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "wav", "a.wav"]);
        let (directory, path) = fixture("exit 0");
        assert_eq!(find_recorder(&path).unwrap().0, "pw-record");
        std::fs::remove_file(directory.join("pw-record")).unwrap();
        assert_eq!(find_recorder(&path), None);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn signal_stop_repairs_sizes_and_removes_private_recording() {
        let (directory, path) = fixture("printf 'RIFF\\000\\000\\000\\000WAVEfmt \\020\\000\\000\\000\\001\\000\\001\\000\\200\\076\\000\\000\\000\\175\\000\\000\\002\\000\\020\\000data\\377\\377\\377\\377\\001\\002' > \"$7\"; trap 'exit 0' INT; while :; do :; done");
        let recorder = started(&path);
        // A fast Enter must not race the script before it writes its fixture and installs SIGINT.
        let ready = Instant::now();
        // The file is there from the moment the shell opens it, so wait for its words and not only for its name.
        while std::fs::metadata(&recorder.file).map_or(0, |file| file.len()) < 46 {
            assert!(ready.elapsed() < Duration::from_secs(10), "the fake recorder did not initialize");
            std::thread::yield_now();
        }
        let recording = recorder.directory.clone();
        let wav = recorder.finish().unwrap();
        assert_eq!(chunk_size(&wav, 4), Some((wav.len() - 8) as u32));
        assert_eq!(chunk_size(&wav, 40), Some(2));
        assert!(!recording.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn dropping_reaps_and_removes_a_cancelled_capture() {
        let (directory, path) = fixture("printf 'started' > \"$7.started\"; while :; do :; done");
        let recorder = started(&path);
        let recording = recorder.directory.clone();
        drop(recorder);
        assert!(!recording.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn players_are_found_in_the_injected_path_order() {
        let (directory, path) = fixture("exit 0");
        assert_eq!(find_player(&path), None, "pw-record is not a player");
        std::fs::write(directory.join("aplay"), "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::write(directory.join("pw-play"), "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.join("pw-play"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(directory.join("aplay"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find_player(&path), Some(directory.join("pw-play")), "pw-play comes before aplay");
        std::fs::remove_file(directory.join("pw-play")).unwrap();
        assert_eq!(find_player(&path), Some(directory.join("aplay")));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn repair_leaves_a_complete_wav_unchanged() {
        let bytes = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x80\x3e\x00\x00\x00\x7d\x00\x00\x02\x00\x10\x00data\x00\x00\x00\x00".to_vec();
        assert_eq!(repair_wav(bytes.clone()), bytes);
    }
}
