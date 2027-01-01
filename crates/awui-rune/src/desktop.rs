//! The desktop shell around the window (awui-desktop's services, wired here): one window per state folder, the
//! server it opens (the one already running, else its own in this process), and a native notification when a run
//! finishes or stops to ask while the window is in the background. Only an ordinary launch is a desktop launch:
//! `--live`, `--demo`, and Rune's headless flags (`--scene`, `--snap`, `--tree`, `--script`) keep the window
//! standalone, so a snapshot never takes the instance lock or starts a server.
//!
//! The tray (Rune's own: StatusNotifierItem on Linux, the status bar on macOS, the notification area on Windows) is
//! the way back to a window its close button hid: config.yml's `desktop_background` (on by default) keeps the app
//! and its runs going with the window shut, as the Electron shell did. Its menu is Electron's minus Force reload,
//! which a native window has no use for, plus the web UI this app's server also serves.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};

use awui_desktop::server::ServerHandle;
use awui_desktop::single_instance::{Activation, Instance, InstanceGuard};

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::State;
use crate::feed::{Row, RowState};

/// What `main` keeps alive for the window's lifetime: dropping it stops an owned server and frees the socket.
pub struct Shell {
    pub server: ServerHandle,
    _guard: InstanceGuard,
}

/// The second-launch requests, handed from `main` to the state once (`AppSpec::init` is a plain fn).
pub static ACTIVATIONS: Mutex<Option<Receiver<Activation>>> = Mutex::new(None);

/// What the tray asks of the window beyond bringing it forward.
pub enum TrayAct {
    NewChat,
    /// The same chats in the browser: this app's server answers there too, on a port only it knows.
    OpenWeb,
}

/// The tray's requests, drained by `poll` (which runs while the window is hidden too, when the handle wakes it).
pub static TRAY_ACTS: Mutex<Option<Receiver<TrayAct>>> = Mutex::new(None);

/// The running app, for bringing a hidden window back (`Tx::focus_window` ignores a hidden one).
static APP: OnceLock<AppHandle<State>> = OnceLock::new();
/// The tray item, kept here so a fresh listing can say how many chats need the person (its tooltip) without the state owning it.
static TRAY: Mutex<Option<Tray>> = Mutex::new(None);

/// config.yml's `desktop_background`, read at start and kept in step with what Settings saves.
pub static KEEP_RUNNING: AtomicBool = AtomicBool::new(true);

const ICON: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.png"));

/// Show the window (creating it again if the close button hid it) and bring it forward.
pub fn bring_forward() {
    if let Some(app) = APP.get() {
        app.open();
    }
}

/// The tray's menu, in the Electron shell's order.
fn menu() -> Vec<TrayItem> {
    vec![TrayItem::action("open", "Open awui"), TrayItem::action("web", "Open in browser"), TrayItem::Separator, TrayItem::action("new", "New chat"), TrayItem::Separator, TrayItem::action("quit", "Quit awui")]
}

/// What a tray event does; split from the tray so a test can drive it without a tray host.
fn on_tray(event: TrayEvent, app: &AppHandle<State>, acts: &Mutex<Sender<TrayAct>>) {
    match event {
        TrayEvent::Activate { token: Some(token) } => app.activate(token),
        TrayEvent::Activate { token: None } => app.open(),
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => app.open(),
            "new" => {
                if let Ok(tx) = acts.lock() {
                    let _ = tx.send(TrayAct::NewChat);
                }
                app.open();
                app.wake();
            }
            "web" => {
                if let Ok(tx) = acts.lock() {
                    let _ = tx.send(TrayAct::OpenWeb);
                }
                app.wake();
            }
            "quit" => app.quit(),
            _ => {}
        },
        _ => {}
    }
}

/// Put the icon in the tray and remember the app's handle. `None` (said once on stderr) leaves the window without a
/// tray, and then closing it quits, since nothing could bring it back.
pub fn tray(app: AppHandle<State>) -> bool {
    let _ = APP.set(app.clone());
    KEEP_RUNNING.store(awui_desktop::server::keeps_running(), Ordering::Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(mut slot) = TRAY_ACTS.lock() {
        *slot = Some(rx);
    }
    let icon = match TrayIcon::from_png(ICON) {
        Ok(icon) => icon,
        Err(error) => {
            eprintln!("awui: tray icon: {error:?}");
            KEEP_RUNNING.store(false, Ordering::Relaxed);
            return false;
        }
    };
    let acts = Mutex::new(tx);
    let spec = TraySpec::new("awui", "awui", icon).tooltip("awui").menu(menu());
    match Tray::new(spec, move |event| on_tray(event, &app, &acts)) {
        Ok(tray) => {
            if let Ok(mut slot) = TRAY.lock() {
                *slot = Some(tray);
            }
            true
        }
        Err(error) => {
            eprintln!("awui: no tray: {error:?}");
            KEEP_RUNNING.store(false, Ordering::Relaxed);
            false
        }
    }
}

/// Remove the tray item when the window is gone.
pub fn drop_tray() {
    if let Ok(mut slot) = TRAY.lock() {
        slot.take();
    }
}

/// The tray's tooltip carries how many chats need the person, the way the web's tab title does (`attention.ts`, ported).
pub fn set_attention(asking: &[String], unread: &[String]) {
    let count = awui_view::attention::attention_count(asking, unread) as u64;
    if let Ok(slot) = TRAY.lock() {
        if let Some(tray) = slot.as_ref() {
            tray.set_tooltip(awui_view::attention::title_with(count, "awui"));
        }
    }
}

/// The close button: hide to the tray while `desktop_background` is on, else quit.
pub fn close_request(_s: &mut State, tx: &mut rune::Tx) -> rune::CloseResponse {
    if !KEEP_RUNNING.load(Ordering::Relaxed) {
        tx.quit();
    }
    rune::CloseResponse::Close
}

/// Whether this argument list asks for an ordinary desktop launch.
pub fn wanted(args: &[String]) -> bool {
    !args.iter().any(|a| matches!(a.as_str(), "--live" | "--demo" | "--scene" | "--snap" | "--shot" | "--tree" | "--script" | "--bench"))
}

/// Become the one window and find its server. `Ok(None)` means another window has been asked to come forward and
/// this process should exit; an error is a reason to print (the window then opens on the invented inbox).
pub fn start() -> Result<Option<Shell>, String> {
    let state_dir = awui_desktop::server::state_dir()?;
    let guard = match awui_desktop::single_instance::acquire(&state_dir) {
        Ok(Instance::First { guard, activations }) => {
            if let Ok(mut slot) = ACTIVATIONS.lock() {
                *slot = Some(activations);
            }
            guard
        }
        Ok(Instance::AlreadyRunning) => return Ok(None),
        Err(error) => return Err(format!("no single-instance lock in {}: {error}", state_dir.display())),
    };
    let server = awui_desktop::server::ensure(&state_dir)?;
    Ok(Some(Shell { server, _guard: guard }))
}

/// What a fresh listing says that a person away from the window would want to hear: a session that was working and
/// now is not ("finished"), and one that started asking. Rows are matched by session id; a new row says nothing.
pub fn alerts(old: &[Row], new: &[Row]) -> Vec<(String, String)> {
    let previous_states: std::collections::HashMap<&str, RowState> = old.iter().map(|row| (row.id.as_str(), row.state)).collect();
    let mut out = Vec::new();
    for row in new.iter().filter(|r| !r.id.is_empty()) {
        let Some(previous) = previous_states.get(row.id.as_str()).copied() else { continue };
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        match (previous, row.state) {
            (prev, RowState::Asking) if prev != RowState::Asking => out.push((title, "Needs your answer".to_string())),
            (RowState::Working, RowState::Done | RowState::Idle) => out.push((title, "Finished".to_string())),
            _ => {}
        }
    }
    out
}

/// The chime's two tones, as the web plays them (`attention.ts`): 660 Hz then 990 Hz, a fifth apart,
/// each a short sine swell. Synthesised to WAV bytes here so no audio dependency is needed; playback
/// shells out to whatever player the machine already has (`paplay`, then `aplay`), and stays silent
/// where neither exists — a chime is a courtesy, never a reason to refuse to start.
pub fn chime_wav() -> Vec<u8> {
    const RATE: u32 = 22_050;
    let tone = |freq: f64, secs: f64, start: usize, samples: &mut [f32]| {
        let n = (secs * RATE as f64) as usize;
        for i in 0..n {
            let t = i as f64 / RATE as f64;
            let env = (std::f64::consts::PI * (i as f64 / n as f64)).sin();
            samples[start + i] = (2.0 * std::f64::consts::PI * freq * t).sin() as f32 * env as f32 * 0.12;
        }
    };
    let total = (0.53 * RATE as f64) as usize;
    let mut samples = vec![0f32; total];
    tone(660.0, 0.40, 0, &mut samples);
    tone(990.0, 0.40, (0.13 * RATE as f64) as usize, &mut samples);
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    let data_len = (samples.len() * 2) as u32;
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    wav
}

/// Play the chime off the UI thread, through the machine's own player when it has one.
pub fn chime() {
    std::thread::spawn(|| {
        use std::io::Write;
        let wav = chime_wav();
        // Windows plays its own sound with the notification.
        for player in if cfg!(windows) { &[][..] } else { &["paplay", "aplay"][..] } {
            let spawned = std::process::Command::new(player)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            if let Ok(mut child) = spawned {
                if child.stdin.as_mut().is_some_and(|stdin| stdin.write_all(&wav).is_ok()) {
                    let _ = child.wait();
                    return;
                }
            }
        }
    });
}

/// Send each alert off the UI thread: the platform command can take a moment and must never hold a frame.
pub fn notify(alerts: Vec<(String, String)>) {
    if alerts.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (title, body) in alerts {
            if let Err(error) = awui_desktop::notify::send(&title, &body) {
                eprintln!("awui: notification: {error}");
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, state: RowState) -> Row {
        Row { title: format!("chat {id}"), subtitle: String::new(), time: String::new(), state, harness: "pi".into(), id: id.into(), live_chat: None, workspace: String::new(), harness_id: "pi".into(), handover: false, computer: None, detail: None }
    }

    #[test]
    fn a_finished_run_and_a_new_question_are_told_and_nothing_else() {
        let old = [row("a", RowState::Working), row("b", RowState::Idle), row("c", RowState::Asking), row("d", RowState::Idle)];
        let new = [row("a", RowState::Done), row("b", RowState::Asking), row("c", RowState::Asking), row("d", RowState::Working), row("e", RowState::Asking)];
        let said = alerts(&old, &new);
        assert_eq!(said, vec![("chat a".to_string(), "Finished".to_string()), ("chat b".to_string(), "Needs your answer".to_string())]);
    }

    #[test]
    fn headless_and_named_server_launches_are_not_desktop_launches() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(wanted(&args(&[])));
        assert!(wanted(&args(&["--light"])));
        assert!(!wanted(&args(&["--scene", "compare", "--snap", "x.png"])));
        assert!(!wanted(&args(&["--live", "http://127.0.0.1:4783"])));
        assert!(!wanted(&args(&["--demo"])));
    }

    #[test]
    fn the_chime_is_two_tones_in_a_wav() {
        let wav = chime_wav();
        assert!(wav.starts_with(b"RIFF"), "a WAV container");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), (wav.len() - 44) as u32, "the data size counts every sample");
        // Two tones a fifth apart, each present somewhere in the half second.
        let fres = |freq: f64| {
            (0..wav.len().saturating_sub(44)).step_by(2).any(|i| {
                let s = i16::from_le_bytes([wav[44 + i], wav[45 + i]]) as f64 / 32767.0;
                let t = (i / 2) as f64 / 22_050.0;
                (2.0 * std::f64::consts::PI * freq * t).sin().abs() > 0.5 && s.abs() > 0.05
            })
        };
        assert!(fres(660.0) && fres(990.0), "both tones sound");
    }

    #[test]
    fn the_tray_menu_offers_open_new_chat_and_quit() {
        let ids: Vec<String> = menu()
            .into_iter()
            .filter_map(|item| match item {
                TrayItem::Action { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, ["open", "web", "new", "quit"]);
    }
}
