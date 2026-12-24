//! Dictation through the real App, scripted microphone and local-only transcription transport.
mod atui_support;
use atui_support::*;
use awui_tui::{app::App, shot::Scene};
use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Fixture { _directory: Directory, path: std::ffi::OsString, pid: Arc<Mutex<Option<u32>>> }
struct Directory(PathBuf);
impl Drop for Directory { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn temporary(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let base = std::env::temp_dir().join(format!("awui-tui-voice-integration-{}-{}-{}", std::process::id(), name, NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir(&base).expect("private fixture folder");
    base
}

fn recorder() -> Fixture {
    let directory = temporary("recorder");
    let file = directory.join("pw-record");
    let pid = Arc::new(Mutex::new(None));
    let marker = pid.clone();
    let script = format!("#!/bin/sh\nprintf '%s' $$ > '{}'\nprintf 'RIFF\\000\\000\\000\\000WAVEfmt \\020\\000\\000\\000\\001\\000\\001\\000\\200\\076\\000\\000\\000\\175\\000\\000\\002\\000\\020\\000data\\377\\377\\377\\377\\001\\002' > \"$7\"\ntrap 'exit 0' INT\nwhile :; do :; done\n", directory.join("child.pid").display());
    // Another process writes the program: were it open here, a recorder another test starts at that moment would
    // inherit the open file and Linux would refuse to run it ("Text file busy").
    let text = directory.join("script");
    std::fs::write(&text, script).expect("fake recorder script");
    assert!(std::process::Command::new("install").args(["-m", "755"]).arg(&text).arg(&file).status().expect("install runs").success(), "fake recorder program");
    Fixture { _directory: Directory(directory.clone()), path: directory.into_os_string(), pid: marker }
}

fn start_recording(ui: &mut Ui, fixture: &Fixture) {
    ui.app.voice.path = fixture.path.clone();
    ui.alt('d');
    assert!(ui.app.voice.recording(), "{}", ui.app.notice);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let pid_path = Path::new(&fixture.path).join("child.pid");
    while !pid_path.exists() {
        assert!(std::time::Instant::now() < deadline, "the fake recorder did not start");
        std::thread::yield_now();
    }
    let pid = loop {
        match std::fs::read_to_string(&pid_path).ok().and_then(|text| text.parse::<u32>().ok()) {
            Some(pid) => break pid,
            None => assert!(std::time::Instant::now() < deadline, "the fake recorder did not report its pid"),
        }
        std::thread::yield_now();
    };
    *fixture.pid.lock().expect("pid") = Some(pid);
    // Let the shell install its trap before Enter, as a real recorder does while listening.
    let wav = ui.app.voice.active.as_ref().and_then(|active| active.recorder.as_ref()).expect("recorder").file.clone();
    while !wav.exists() {
        assert!(std::time::Instant::now() < deadline, "the fake recorder did not initialize");
        std::thread::yield_now();
    }
    ui.draw();
}

fn recording_directory(app: &App) -> PathBuf {
    app.voice.active.as_ref().and_then(|active| active.recorder.as_ref()).and_then(|recorder| recorder.file.parent()).expect("recording directory").to_owned()
}

fn settle(ui: &mut Ui) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ui.app.voice.active.is_some() {
        assert!(std::time::Instant::now() < deadline, "transcription did not settle: {}", ui.app.notice);
        awui_tui::voice::tick(&mut ui.app);
        std::thread::yield_now();
    }
    ui.draw();
}

fn voice_enabled(app: &mut App) {
    app.boot = Some(serde_json::from_value(json!({"voiceMode":"toggle","version":"test","build":"test","auth":{"mode":"local","remoteEnabled":false},"harnesses":[],"roots":[],"home":""})).expect("voice bootstrap"));
    app.voice.language = "en".into();
}

fn transcript(response: &'static str, status: &'static str) -> (Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>, String) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("loopback voice listener");
    let base = format!("http://{}", listener.local_addr().expect("voice address"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let capture = requests.clone();
    let server = std::thread::spawn(move || {
        let Ok((mut socket, _)) = listener.accept() else { return };
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 8192];
        let headers = loop {
            let count = socket.read(&mut buffer).expect("voice request");
            assert!(count > 0, "voice request ended early");
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") { break at + 4; }
        };
        let head = String::from_utf8_lossy(&bytes[..headers]).into_owned();
        assert!(head.starts_with("POST /api/voice/transcribe?mime=audio%2Fwav&durationMs="), "{head}");
        assert!(head.contains("&language=en"), "{head}");
        let length = head.lines().find_map(|line| line.split_once(':').filter(|(key, _)| key.eq_ignore_ascii_case("content-length")).map(|(_, value)| value.trim().parse::<usize>().expect("body length"))).expect("body length");
        while bytes.len() < headers + length {
            let count = socket.read(&mut buffer).expect("voice body");
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
        }
        capture.lock().expect("requests").push(head);
        assert!(&bytes[headers..headers + 4] == b"RIFF");
        assert_ne!(&bytes[headers + 4..headers + 8], &[0, 0, 0, 0]);
        socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes()).expect("voice response");
    });
    (requests, server, base)
}

#[test]
fn enter_transcribes_into_the_original_draft_and_never_sends() {
    let (requests, server, base) = transcript(r#"{"text":"spoken at the cursor","provider":"openai-compatible"}"#, "200 OK");
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.set_recorded_transport(&base);
    ui.paste("before after");
    ui.app.composer.left(); ui.app.composer.left(); ui.app.composer.left(); ui.app.composer.left(); ui.app.composer.left(); ui.app.composer.left();
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    let directory = recording_directory(&ui.app);
    ui.enter();
    assert!(!ui.app.voice.recording());
    assert_eq!(ui.app.draft().text, "before after");
    assert!(requests.lock().expect("requests").is_empty());
    settle(&mut ui);
    assert_eq!(ui.app.draft().text, "before spoken at the cursor after");
    assert!(!directory.exists());
    assert!(!ui.has("Type a prompt first"));
    assert!(!requests.lock().expect("requests").iter().any(|request| request.contains("/messages")), "dictation sends no prompt");
    server.join().expect("voice transport");
}

#[test]
fn escape_discards_without_stopping_a_running_agent() {
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.session.as_mut().expect("session").value["status"] = json!("running");
    ui.app.recompute(true);
    ui.paste("keep me");
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    let directory = recording_directory(&ui.app);
    ui.esc();
    assert!(!ui.app.voice.active.is_some());
    assert!(!directory.exists());
    assert_eq!(ui.app.draft().text, "keep me");
    assert_eq!(ui.app.session.as_ref().expect("session").value["status"], "running");
}

#[test]
fn escape_discards_with_an_idle_agent_and_before_a_waiting_approval() {
    for waiting in [false, true] {
        let mut ui = mount_scene(Scene::Plain);
        voice_enabled(&mut ui.app);
        if waiting {
            ui.app.session.as_mut().expect("session").value["pending"] = json!([{"id":"ask","kind":"select","title":"Run it?","options":["Approve","Deny"]}]);
            ui.app.recompute(true);
        }
        assert_eq!(ui.app.status().approval, waiting);
        let fixture = recorder();
        start_recording(&mut ui, &fixture);
        let directory = recording_directory(&ui.app);
        ui.esc();
        assert!(ui.app.voice.active.is_none(), "waiting: {waiting}");
        assert!(!directory.exists());
        assert_eq!(ui.app.notice, "", "nothing was sent to the agent");
    }
}

#[test]
fn server_errors_keep_the_draft_and_show_the_servers_reason() {
    let (_requests, server, base) = transcript(r#"{"error":{"code":"voice_not_configured","message":"Transcription is not configured"}}"#, "409 Conflict");
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.set_recorded_transport(&base);
    ui.paste("keep this draft");
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    let directory = recording_directory(&ui.app);
    ui.enter();
    settle(&mut ui);
    assert_eq!(ui.app.draft().text, "keep this draft");
    assert!(ui.app.notice.contains("Transcription is not configured"), "{}", ui.app.notice);
    assert!(!directory.exists());
    server.join().expect("voice transport");
}

#[test]
fn voice_off_palette_has_the_reason_and_never_runs_a_recorder() {
    let mut ui = mount_scene(Scene::Plain);
    ui.app.voice.path = "/definitely/no/recorder".into();
    ui.palette("dictate");
    let entry = ui.app.palette.as_ref().and_then(|palette| palette.selected()).expect("dictate row");
    assert_eq!(entry.item.section, "Chats");
    assert_eq!(entry.item.hint.as_deref(), Some("alt+d"));
    assert_eq!(entry.disabled.as_deref(), Some("Voice is off in Settings"));
    ui.enter();
    assert_eq!(ui.app.notice, "Voice is off in Settings");
    assert!(ui.app.voice.active.is_none());
}

#[test]
fn enabled_voice_without_a_recorder_says_what_to_install() {
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.voice.path = "/definitely/no/recorder".into();
    ui.alt('d');
    assert_eq!(ui.app.notice, "Install pw-record, parecord or arecord");
    assert!(ui.app.voice.active.is_none());
}

#[test]
fn quitting_reaps_the_recorder_and_removes_speech() {
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    let directory = recording_directory(&ui.app);
    let pid = fixture.pid.lock().expect("pid").expect("started pid");
    ui.app.quit = true;
    drop(ui);
    assert!(!directory.exists());
    #[cfg(unix)]
    assert!(!Path::new(&format!("/proc/{pid}")).exists(), "recording child {pid} is still alive");
}

#[test]
fn transcription_is_delivered_to_the_tab_that_was_open_when_spoken() {
    let (requests, server, base) = transcript(r#"{"text":"original chat only","provider":"openai-compatible"}"#, "200 OK");
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.set_recorded_transport(&base);
    let original = ui.app.tab_id.clone();
    let mut app = awui_tui::shot::app(Scene::Showcase, false).expect("other chat");
    ui.app.set_session_in_tab(app.session.take().expect("session"), true);
    ui.app.composer.draft.text = "another chat's draft".into();
    ui.app.switch_tab(ui.app.tabs.tabs.iter().position(|tab| tab.key == original).expect("original tab"));
    ui.app.composer.clear();
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    ui.enter();
    let other = ui.app.tabs.tabs.iter().position(|tab| tab.key != original).expect("other tab");
    ui.app.switch_tab(other);
    assert_ne!(ui.app.tab_id, original);
    settle(&mut ui);
    assert_eq!(ui.app.live.values().filter(|live| live.composer.draft.text.contains("original chat only")).count(), 1);
    assert_eq!(ui.app.live.get(&original).expect("original live tab").composer.draft.text, "original chat only");
    assert_eq!(ui.app.live.get(&original).expect("original live tab").composer.draft.cursor, "original chat only".len());
    assert!(requests.lock().expect("requests").len() == 1);
    server.join().expect("voice transport");
}

#[test]
fn a_chat_closed_during_transcription_drops_the_words_with_a_notice() {
    let (_requests, server, base) = transcript(r#"{"text":"nowhere to go","provider":"openai-compatible"}"#, "200 OK");
    let mut ui = mount_scene(Scene::Plain);
    voice_enabled(&mut ui.app);
    ui.app.set_recorded_transport(&base);
    let original = ui.app.tab_id.clone();
    let mut other = awui_tui::shot::app(Scene::Showcase, false).expect("other chat");
    ui.app.set_session_in_tab(other.session.take().expect("session"), true);
    ui.app.switch_tab(ui.app.tabs.tabs.iter().position(|tab| tab.key == original).expect("original tab"));
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    ui.enter();
    let original_tab = ui.app.tabs.tabs.iter().position(|tab| tab.key == original).expect("source tab");
    ui.app.tabs.active = original_tab as i64;
    ui.app.close_tab();
    settle(&mut ui);
    assert!(ui.app.notice.contains("closed; the words were discarded"), "{}", ui.app.notice);
    server.join().expect("voice transport");
}

#[test]
fn recording_and_transcribing_status_fit_the_composers_status_row() {
    let directory = PathBuf::from("/tmp/tui-voice");
    let _ = std::fs::create_dir_all(&directory);
    let mut ui = mount_scene(Scene::Plain);
    resize(&mut ui, 80, 40);
    voice_enabled(&mut ui.app);
    std::fs::write(directory.join("normal.txt"), ui.text()).expect("normal frame");
    std::fs::write(directory.join("normal.json"), serde_json::to_string_pretty(&awui_tui::shot::frame(&ui.terminal)).expect("normal cells")).expect("normal json");
    let fixture = recorder();
    start_recording(&mut ui, &fixture);
    let recording = ui.row("● rec");
    assert!(recording.contains("Enter stops · Esc discards"));
    std::fs::write(directory.join("recording.txt"), ui.text()).expect("recording frame");
    std::fs::write(directory.join("recording.json"), serde_json::to_string_pretty(&awui_tui::shot::frame(&ui.terminal)).expect("recording cells")).expect("recording json");
    ui.enter();
    let transcribing = ui.row("Transcribing…");
    assert_eq!(transcribing.find("Transcribing…"), recording.find("● rec"));
    std::fs::write(directory.join("transcribing.txt"), ui.text()).expect("transcribing frame");
    std::fs::write(directory.join("transcribing.json"), serde_json::to_string_pretty(&awui_tui::shot::frame(&ui.terminal)).expect("transcribing cells")).expect("transcribing json");
    assert!(transcribing.find("Transcribing…").is_some_and(|x| x > 0));
    ui.esc();
}
