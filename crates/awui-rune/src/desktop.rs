//! The desktop shell around the window (awui-desktop's services, wired here): one window per state folder, the
//! server it opens (the one already running, else its own in this process), and a native notification when a run
//! finishes or stops to ask while the window is in the background. Only an ordinary launch is a desktop launch:
//! `--live`, `--demo`, and Rune's headless flags (`--scene`, `--snap`, `--tree`, `--script`) keep the window
//! standalone, so a snapshot never takes the instance lock or starts a server.

use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use awui_desktop::server::ServerHandle;
use awui_desktop::single_instance::{Activation, Instance, InstanceGuard};

use crate::feed::{Row, RowState};

/// What `main` keeps alive for the window's lifetime: dropping it stops an owned server and frees the socket.
pub struct Shell {
    pub server: ServerHandle,
    _guard: InstanceGuard,
}

/// The second-launch requests, handed from `main` to the state once (`AppSpec::init` is a plain fn).
pub static ACTIVATIONS: Mutex<Option<Receiver<Activation>>> = Mutex::new(None);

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
    let mut out = Vec::new();
    for row in new.iter().filter(|r| !r.id.is_empty()) {
        let Some(before) = old.iter().find(|o| o.id == row.id) else { continue };
        let title = if row.title.is_empty() { "A chat".to_string() } else { row.title.clone() };
        match (before.state, row.state) {
            (prev, RowState::Asking) if prev != RowState::Asking => out.push((title, "Needs your answer".to_string())),
            (RowState::Working, RowState::Done | RowState::Idle) => out.push((title, "Finished".to_string())),
            _ => {}
        }
    }
    out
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
        Row { title: format!("chat {id}"), subtitle: String::new(), time: String::new(), state, harness: "pi", id: id.into(), live_chat: None, workspace: String::new(), harness_id: "pi".into() }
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
}
