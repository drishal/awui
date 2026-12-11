//! One project's shells (`src/server/terminal.ts`): a real PTY per terminal, its
//! output kept as a bounded replay (1 MiB), and a stream that replays what a
//! reconnecting client missed in pieces of at most 64 KiB, then follows it live.
//! Bytes only: the web client draws the screen with its own VT engine.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::broadcast;

/// The replay a terminal keeps: one mebibyte of its latest output.
const MAX_REPLAY: usize = 1024 * 1024;
/// One replay event carries at most this much text.
pub const REPLAY_CHUNK: usize = 64 * 1024;
/// A shell's output queue is bounded: a client that falls this far behind takes a replay.
const BROADCAST_CAPACITY: usize = 1024;
/// At most this many shells per workspace; and this many opens a minute.
const MAX_PER_WORKSPACE: usize = 5;
const MAX_CREATES_PER_MINUTE: usize = 30;
/// One write carries at most this much (the schema's own bound).
pub const WRITE_MAX: usize = 16_384;

/// What a terminal's stream carries.
#[derive(Debug, Clone)]
pub enum TerminalEvent {
    Data(Vec<u8>),
    Exit(Option<i32>),
}

/// A replay cut into pieces a client can draw without one giant frame. Splitting
/// by characters never cuts a UTF-8 sequence or a surrogate pair in the text.
fn replay_pieces(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(REPLAY_CHUNK)
        .map(|piece| piece.iter().collect())
        .collect()
}

/// A terminal id in the shape the TypeScript server's `randomUUID` gives: an id
/// is opaque, but a client and its tests have only ever seen this one shape.
fn terminal_id() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

/// One live shell.
pub struct Terminal {
    pub id: String,
    pub workspace_id: String,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    replay: Mutex<Vec<u8>>,
    /// The exit status, once the shell is gone: a client that arrives later is told.
    exit_code: Mutex<Option<Option<i32>>>,
    exited: AtomicBool,
    tx: broadcast::Sender<TerminalEvent>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal").field("id", &self.id).finish()
    }
}

impl Terminal {
    /// Type into the shell.
    pub fn write(&self, data: &[u8]) -> Result<(), TerminalError> {
        let Ok(mut writer) = self.writer.lock() else {
            return Err(TerminalError {
                status: 500,
                code: "terminal_failed",
                message: "The shell is unavailable".to_string(),
            });
        };
        writer
            .write_all(data)
            .and_then(|_| writer.flush())
            .map_err(|_| TerminalError {
                status: 410,
                code: "terminal_closed",
                message: "This shell has closed".to_string(),
            })
    }

    /// Resize it to the client's grid.
    pub fn resize(&self, cols: u16, rows: u16) {
        if let Ok(master) = self.master.lock() {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    /// The replay, cut into pieces a client can draw without one giant frame.
    pub fn replay_bytes(&self) -> Vec<u8> {
        self.replay.lock().map(|replay| replay.clone()).unwrap_or_default()
    }

    pub fn replay_chunks(&self) -> Vec<String> {
        let buffer = self.replay_bytes();
        replay_pieces(&String::from_utf8_lossy(&buffer))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TerminalEvent> {
        self.tx.subscribe()
    }

    /// The replay and a receiver for everything after it, taken together. Output
    /// published while a viewer joins lands either in the replay or on the stream,
    /// never in neither and never in both: the reader holds the replay lock while
    /// it publishes, and this holds it while it takes the snapshot and subscribes.
    pub fn subscribe_with_replay_bytes(&self) -> (Vec<u8>, broadcast::Receiver<TerminalEvent>) {
        match self.replay.lock() {
            Ok(replay) => {
                let receiver = self.tx.subscribe();
                (replay.clone(), receiver)
            }
            Err(_) => (Vec::new(), self.tx.subscribe()),
        }
    }
    /// The ordinary HTTP stream still frames its replay as text for the shared screen engine.
    pub fn subscribe_with_replay(&self) -> (Vec<String>, broadcast::Receiver<TerminalEvent>) {
        let (replay, receiver) = self.subscribe_with_replay_bytes();
        (replay_pieces(&String::from_utf8_lossy(&replay)), receiver)
    }

    /// The exit status when the shell has already gone (a client that arrives after
    /// it left still sees the `exit` event).
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code.lock().ok().and_then(|code| *code).flatten()
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    /// Keep one chunk for replay and hand it to every viewer in one step, under
    /// the replay lock a joining viewer also takes (see `subscribe_with_replay`).
    fn publish(&self, bytes: &[u8]) {
        if let Ok(mut replay) = self.replay.lock() {
            replay.extend_from_slice(bytes);
            if replay.len() > MAX_REPLAY {
                let cut = replay.len() - MAX_REPLAY;
                replay.drain(..cut);
            }
            let _ = self.tx.send(TerminalEvent::Data(bytes.to_vec()));
        }
    }

    /// Hang up the shell. The child itself belongs to its wait thread, so this never
    /// waits on a shell that is still running.
    pub fn close(&self) {
        if let Ok(mut killer) = self.killer.lock() {
            let _ = killer.kill();
        }
        if let Ok(master) = self.master.lock() {
            let _ = master.take_writer();
        }
    }
}

/// Every shell this process keeps, one per create.
#[derive(Debug, Default)]
pub struct Terminals {
    by_id: Mutex<HashMap<String, Arc<Terminal>>>,
    /// When each workspace last opened a shell, for the per-minute cap.
    openings: Mutex<HashMap<String, Vec<i64>>>,
}

impl Terminals {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a shell in a project at the server's own shell or `/bin/sh`.
    pub fn create(
        &self,
        workspace_id: &str,
        cwd: &std::path::Path,
        cols: u16,
        rows: u16,
    ) -> Result<Arc<Terminal>, TerminalError> {
        self.create_with_environment(workspace_id, cwd, cols, rows, None, None, false)
    }

    /// A linked target uses its own saved environment, never the caller's process environment.
    pub(crate) fn create_with_environment(
        &self,
        workspace_id: &str,
        cwd: &std::path::Path,
        cols: u16,
        rows: u16,
        shell: Option<String>,
        home: Option<String>,
        interactive: bool,
    ) -> Result<Arc<Terminal>, TerminalError> {
        // A workspace keeps a bounded number of shells, and opens a bounded number a
        // minute: a stuck client cannot fill the machine.
        let now = now_ms();
        if let Ok(openings) = self.openings.lock() {
            let recent: Vec<i64> = openings
                .get(workspace_id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|at| now - at < 60_000)
                .collect();
            if recent.len() >= MAX_CREATES_PER_MINUTE {
                return Err(TerminalError {
                    status: 429,
                    code: "terminal_rate",
                    message: "Too many terminals opened; wait a minute".to_string(),
                });
            }
        }
        let live = self
            .by_id
            .lock()
            .map(|shells| {
                shells
                    .values()
                    .filter(|shell| shell.workspace_id == workspace_id && !shell.has_exited())
                    .count()
            })
            .unwrap_or(0);
        // An exited shell still holds its replay for a minute; a new one may replace it.
        if live >= MAX_PER_WORKSPACE {
            return Err(TerminalError {
                status: 409,
                code: "terminal_limit",
                message: format!("At most {MAX_PER_WORKSPACE} terminals per workspace"),
            });
        }
        if let Ok(mut openings) = self.openings.lock() {
            let mut window: Vec<i64> = openings
                .get(workspace_id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|at| now - at < 60_000)
                .collect();
            window.push(now);
            openings.insert(workspace_id.to_string(), window);
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows.clamp(4, 120),
                cols: cols.clamp(10, 400),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| TerminalError {
                status: 500,
                code: "terminal_failed",
                message: format!("The shell could not start: {error}"),
            })?;
        let shell = shell.map_or_else(|| std::env::var("SHELL"), |shell| Ok(shell))
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".to_string());
        let mut command = CommandBuilder::new(shell);
        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        if let Some(home) = home { command.env("HOME", home); }
        if interactive { command.arg("-i"); }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| TerminalError {
                status: 500,
                code: "terminal_failed",
                message: format!("The shell could not start: {error}"),
            })?;
        let killer = child.clone_killer();
        drop(pair.slave);
        let writer = pair.master.take_writer().map_err(|error| TerminalError {
            status: 500,
            code: "terminal_failed",
            message: format!("The shell could not start: {error}"),
        })?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| TerminalError {
                status: 500,
                code: "terminal_failed",
                message: format!("The shell could not start: {error}"),
            })?;
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let terminal = Arc::new(Terminal {
            id: terminal_id(),
            workspace_id: workspace_id.to_string(),
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            replay: Mutex::new(Vec::new()),
            exit_code: Mutex::new(None),
            exited: AtomicBool::new(false),
            tx: tx.clone(),
        });
        // The PTY reader is blocking: its own thread reads, remembers, and broadcasts.
        let reader_terminal = Arc::clone(&terminal);
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => reader_terminal.publish(&buffer[..read]),
                    Err(_) => break,
                }
            }
        });
        // The child's exit is one event: a client stops drawing a shell that is gone.
        let exit_terminal = Arc::clone(&terminal);
        std::thread::spawn(move || {
            // The child belongs to this thread alone: closing the terminal hangs up
            // through the killer, never through a lock this wait holds.
            let status = child.wait().ok().map(|status| status.exit_code() as i32);
            if let Ok(mut code) = exit_terminal.exit_code.lock() {
                *code = Some(status);
            }
            exit_terminal.exited.store(true, Ordering::SeqCst);
            let _ = exit_terminal.tx.send(TerminalEvent::Exit(status));
        });
        if let Ok(mut shells) = self.by_id.lock() {
            shells.insert(terminal.id.clone(), Arc::clone(&terminal));
        }
        Ok(terminal)
    }

    #[doc(hidden)]
    pub fn count_for_test(&self) -> usize {
        self.by_id.lock().map(|shells| shells.len()).unwrap_or(0)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Terminal>> {
        self.by_id.lock().ok()?.get(id).cloned()
    }

    /// Forget a shell, hanging it up first: a removed shell has no owner, so it
    /// must not outlive the client that dropped it. Closing twice is harmless.
    pub fn remove(&self, id: &str) -> bool {
        let gone = self
            .by_id
            .lock()
            .map(|mut shells| shells.remove(id))
            .ok()
            .flatten();
        if let Some(shell) = gone {
            shell.close();
            return true;
        }
        false
    }

    /// A viewer has gone away. An exited shell keeps its replay and its final exit
    /// event. An unobserved live shell has no other writer, so it can be closed.
    pub fn viewer_gone(&self, id: &str) {
        let Some(shell) = self.get(id) else { return };
        // Read the count only after the leaving viewer dropped its own receiver.
        if shell.has_exited() || shell.tx.receiver_count() != 0 {
            return;
        }
        drop(shell);
        // `remove` hangs the shell up, so the last viewer takes the process with it.
        self.remove(id);
    }

    pub fn shutdown(&self) {
        let shells: Vec<Arc<Terminal>> = self
            .by_id
            .lock()
            .map(|shells| shells.values().cloned().collect())
            .unwrap_or_default();
        for shell in shells {
            shell.close();
        }
        if let Ok(mut shells) = self.by_id.lock() {
            shells.clear();
        }
    }
}

/// A killer that does nothing, for the replay test's stand-in terminal.
#[cfg(test)]
#[derive(Debug)]
struct NoKiller;

#[cfg(test)]
impl ChildKiller for NoKiller {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(NoKiller)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_never_exceeds_the_chunk() {
        let (tx, _) = broadcast::channel(4);
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let terminal = Terminal {
            id: "t".into(),
            workspace_id: "w".into(),
            writer: Mutex::new(Box::new(std::io::sink())),
            master: Mutex::new(pair.master),
            killer: Mutex::new(Box::new(NoKiller)),
            replay: Mutex::new(vec![b'x'; 200_000]),
            exit_code: Mutex::new(None),
            exited: AtomicBool::new(false),
            tx,
        };
        let chunks = terminal.replay_chunks();
        assert!(chunks.len() >= 4);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.chars().count() <= REPLAY_CHUNK)
        );
    }


    #[test]
    fn a_shell_runs_a_bounded_command_in_a_temp_directory() {
        let terminals = Terminals::new();
        let directory = std::env::temp_dir().join(format!("awui-terminal-test-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let terminal = terminals.create("w", &directory, 80, 24).expect("a PTY for this test");
        terminal.write(b"printf 'terminal-replay-probe\\n'\r").expect("write one bounded probe");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let replay = terminal.replay_chunks().join("");
            if replay.matches("terminal-replay-probe").count() >= 2 {
                println!("bounded terminal replay: {:?}", replay);
                terminal.close();
                let _ = std::fs::remove_dir_all(directory);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let replay = terminal.replay_chunks().join("");
        terminal.close();
        let _ = std::fs::remove_dir_all(directory);
        panic!("shell echoed but did not execute the probe; replay was {:?}", replay);
    }


    #[test]
    fn a_shell_exit_is_published_after_a_bounded_command() {
        let terminals = Terminals::new();
        let directory = std::env::temp_dir().join(format!("awui-terminal-exit-test-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let terminal = terminals.create("w", &directory, 80, 24).expect("a PTY for this exit test");
        let mut receiver = terminal.subscribe();
        terminal.write(b"exit\r").expect("write the shell exit command");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match receiver.try_recv() {
                Ok(TerminalEvent::Exit(code)) => {
                    terminal.close();
                    let _ = std::fs::remove_dir_all(directory);
                    assert_eq!(code, Some(0), "the shell accepted exit without a start-up command failure");
                    return;
                }
                Ok(TerminalEvent::Data(_)) => {}
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => break_panic(format!("live receiver ended before exit: {error:?}")),
            }
        }
        let replay = terminal.replay_chunks().join("");
        terminal.close();
        let _ = std::fs::remove_dir_all(directory);
        panic!("shell did not publish its exit event; replay was {:?}", replay);
    }

    fn break_panic(message: String) -> ! {
        panic!("{message}")
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "awui-terminal-{name}-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn the_last_viewer_closes_an_unobserved_live_shell() {
        let terminals = Terminals::new();
        let directory = scratch("viewer-gone");
        let terminal = terminals.create("w", &directory, 80, 24).expect("a PTY for this test");
        let id = terminal.id.clone();
        let viewer = terminal.subscribe();
        drop(viewer);
        terminals.viewer_gone(&id);
        assert!(terminals.get(&id).is_none(), "the last viewer's shell is closed and forgotten");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_shell_with_another_viewer_stays() {
        let terminals = Terminals::new();
        let directory = scratch("viewer-stays");
        let terminal = terminals.create("w", &directory, 80, 24).expect("a PTY for this test");
        let id = terminal.id.clone();
        let first = terminal.subscribe();
        let second = terminal.subscribe();
        drop(first);
        terminals.viewer_gone(&id);
        assert!(terminals.get(&id).is_some(), "one viewer remains, so the shell stays");
        drop(second);
        terminals.viewer_gone(&id);
        assert!(terminals.get(&id).is_none(), "the final viewer closes the shell");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn an_exited_shell_keeps_its_replay() {
        let terminals = Terminals::new();
        let directory = scratch("viewer-exit");
        let terminal = terminals.create("w", &directory, 80, 24).expect("a PTY for this test");
        let id = terminal.id.clone();
        let viewer = terminal.subscribe();
        terminal.write(b"exit\r").expect("write the shell exit command");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !terminal.has_exited() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(terminal.has_exited(), "the shell exited before its replay is kept");
        drop(viewer);
        terminals.viewer_gone(&id);
        let kept = terminals.get(&id).expect("an exited shell keeps its replay for a late viewer");
        assert_eq!(kept.exit_code(), Some(0));
        terminals.remove(&id);
        let _ = std::fs::remove_dir_all(directory);
    }
}
