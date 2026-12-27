//! One project's shells (`src/server/terminal.ts`): a real PTY per terminal, its
//! output kept as a bounded replay (1 MiB), and a stream that replays what a
//! reconnecting client missed in pieces of at most 64 KiB, then follows it live.
//! Bytes only: the web client draws the screen with its own VT engine.
//!
//! Lifetime is the reference's, too: closing hangs up every process group the
//! shell's session still holds (SIGHUP then SIGCONT, the shell's group first),
//! closes the PTY, and a few seconds later SIGKILLs only the shell's own group,
//! guarded by the start time captured when the shell was created. An exited
//! shell keeps its replay for a minute, then its leftover session is hung up
//! and the record is evicted; that eviction never SIGKILLs. Shutdown closes
//! everything and waits out the grace (`drain`), bounded by the grace itself.
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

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
/// How long after a close the shell's own group is killed outright, and how
/// long an exited terminal's replay is kept for a late viewer (`terminal.ts`).
pub const DEFAULT_KILL_GRACE: Duration = Duration::from_secs(3);
pub const DEFAULT_REPLAY_KEEP: Duration = Duration::from_secs(60);
/// The longest an exit waits for the shell's last output to be read.
const EXIT_DRAIN: Duration = Duration::from_secs(1);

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

/// Armed group kills shared by every shell of one registry: `drain` waits for
/// this count, so a shutdown never outruns a grace it just armed.
#[derive(Debug, Default)]
struct Grace {
    armed: AtomicUsize,
}

impl Grace {
    fn arm(&self) {
        self.armed.fetch_add(1, Ordering::SeqCst);
    }

    fn disarm(&self) {
        self.armed.fetch_sub(1, Ordering::SeqCst);
    }

    fn idle(&self) -> bool {
        self.armed.load(Ordering::SeqCst) == 0
    }
}

/// The exit-replay eviction is cancellable: closing the record must not leave a
/// sleeping thread holding its descriptors for the rest of the minute.
#[derive(Debug, Default)]
struct EvictState {
    cancelled: Mutex<bool>,
    changed: Condvar,
}

/// The reader's stop side. On Unix the blocked poll wakes on a socket pair even
/// while the shell's background jobs still hold the PTY; on Windows the ConPTY
/// closes with the child and the read ends there.
struct ReaderStop {
    #[cfg(unix)]
    wake: Option<std::os::unix::net::UnixStream>,
    done: Arc<AtomicBool>,
}

impl ReaderStop {
    #[cfg(unix)]
    fn pair() -> std::io::Result<(Self, std::os::unix::net::UnixStream)> {
        let (wake, reader) = std::os::unix::net::UnixStream::pair()?;
        Ok((
            Self { wake: Some(wake), done: Arc::new(AtomicBool::new(false)) },
            reader,
        ))
    }

    #[cfg(not(unix))]
    fn pair() -> std::io::Result<(Self, ())> {
        Ok((Self { done: Arc::new(AtomicBool::new(false)) }, ()))
    }

    /// Unblocks the reader loop without waiting for the shell's jobs to let go
    /// of the PTY, so a closed terminal never leaves its reader thread behind.
    fn stop(&self) {
        #[cfg(unix)]
        if let Some(wake) = &self.wake {
            let _ = wake.shutdown(std::net::Shutdown::Both);
        }
    }

    fn finished(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    /// A stand-in for the replay test's terminal, which has no reader thread.
    #[cfg(test)]
    fn stopped() -> Self {
        #[cfg(unix)]
        return Self {
            wake: std::os::unix::net::UnixStream::pair()
                .ok()
                .map(|(wake, _reader)| wake),
            done: Arc::new(AtomicBool::new(true)),
        };
        #[cfg(not(unix))]
        Self { done: Arc::new(AtomicBool::new(true)) }
    }
}

/// Every shell this process keeps, one per create.
#[derive(Debug, Default)]
struct Registry {
    by_id: Mutex<HashMap<String, Arc<Terminal>>>,
    /// When each workspace last opened a shell, for the per-minute cap.
    openings: Mutex<HashMap<String, Vec<i64>>>,
}

/// One live shell.
pub struct Terminal {
    pub id: String,
    pub workspace_id: String,
    /// The shell's pid when the PTY reports one. `None` (or a number no real
    /// process can have) is closed through its descriptors only: kill(-0) and
    /// kill(1) would reach the server's own group or init.
    pid: Option<u32>,
    /// The shell's start time (Linux `/proc` ticks) read at creation, before any
    /// close: the identity that tells our shell's pid from a stranger's reused one.
    start_ticks: Option<String>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    reader_stop: ReaderStop,
    replay: Mutex<Vec<u8>>,
    /// The exit status, once the shell is gone: a client that arrives later is told.
    exit_code: Mutex<Option<Option<i32>>>,
    exited: AtomicBool,
    /// The first close owns the hang-up: a late eviction timer must not repeat it.
    closed: AtomicBool,
    exited_at: Mutex<Option<i64>>,
    evict: EvictState,
    /// Which armed grace kill is current; a repeated close replaces the old one.
    kill_generation: AtomicU64,
    kill_grace: Duration,
    grace: Arc<Grace>,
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
        if self.closed.load(Ordering::SeqCst) {
            return Err(TerminalError {
                status: 410,
                code: "terminal_closed",
                message: "This shell has closed".to_string(),
            });
        }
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
        if let Ok(master) = self.master.lock()
            && let Some(master) = master.as_ref()
        {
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

    /// The shell's own pid, when the PTY reports a real process.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Whether the PTY reader thread has ended (its stop was honoured).
    #[doc(hidden)]
    pub fn reader_finished(&self) -> bool {
        self.reader_stop.finished()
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

    /// Hang up the shell and arm the bounded SIGKILL of its own group. The call
    /// itself never waits out the grace: a timer thread does, and `drain` waits
    /// for those timers at shutdown. The process scan and signals run without
    /// any PTY lock; only the actual kill holds the killer.
    pub fn close(self: &Arc<Self>) {
        self.closed.store(true, Ordering::SeqCst);
        self.cancel_eviction();
        #[cfg(unix)]
        {
            let live = !self.has_exited();
            let Some(pid) = self.pid.filter(|pid| *pid > 1) else {
                // No real process to signal: close the descriptors and stop the reader.
                self.stop_reader();
                self.close_writer();
                self.close_master();
                return;
            };
            // The tty only names the session while the shell lives (macOS has no
            // /proc); read it before the hang-up takes the shell away.
            let tty = if live { crate::terminal_sweep::tty_of(pid) } else { None };
            crate::terminal_sweep::hang_up_session(
                pid,
                &crate::terminal_sweep::SweepOptions {
                    tty: tty.clone(),
                    exited_at: self.exited_at(),
                    start_ticks: self.start_ticks.clone(),
                },
            );
            if live {
                self.kill_child();
            }
            self.stop_reader();
            if live {
                self.arm_group_kill(pid, tty);
            }
            self.close_writer();
            self.close_master();
        }
        #[cfg(not(unix))]
        {
            let live = !self.has_exited();
            // ConPTY has no sessions or SIGHUP: taskkill /T /F is the one safe tree
            // kill, and only while the shell is known to still be ours.
            if live {
                if let Some(pid) = self.pid.filter(|pid| *pid > 1) {
                    let _ = awui_core::process::command("taskkill.exe", &[])
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
                self.kill_child();
            }
            self.stop_reader();
            self.close_writer();
            self.close_master();
        }
    }

    /// The shell itself, never pid 0/1 and never the whole user's process set.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn kill_child(&self) {
        let Some(pid) = self.pid.filter(|pid| *pid > 1) else {
            return;
        };
        #[cfg(target_os = "linux")]
        if let Some(expected) = self.start_ticks.as_deref()
            && crate::terminal_sweep::start_ticks_of(pid).as_deref() != Some(expected)
        {
            // The pid was already reused by a stranger before this signal.
            return;
        }
        if let Ok(mut killer) = self.killer.lock() {
            let _ = killer.kill();
        }
    }

    /// Sends the writer's end-of-file (portable-pty's writer drop does that) and
    /// leaves a sink in its place; later writes answer closed from the flag above.
    fn close_writer(&self) {
        if let Ok(mut writer) = self.writer.lock() {
            *writer = Box::new(std::io::sink());
        }
    }

    fn stop_reader(&self) {
        self.reader_stop.stop();
    }

    /// Drops the PTY master: on Windows that closes the ConPTY output pipe, so a
    /// reader waiting on it ends; on Unix the reader's own descriptor was stopped
    /// above, and the process holds no stale PTY handle after a close.
    fn close_master(&self) {
        if let Ok(mut master) = self.master.lock() {
            *master = None;
        }
    }

    fn exited_at(&self) -> Option<i64> {
        self.exited_at.lock().ok().and_then(|at| *at)
    }

    fn cancel_eviction(&self) {
        if let Ok(mut cancelled) = self.evict.cancelled.lock() {
            *cancelled = true;
            self.evict.changed.notify_all();
        }
    }

    /// After the grace, kill only the shell's own group, and only when the pid
    /// is still the very shell that was started.
    #[cfg(unix)]
    fn arm_group_kill(self: &Arc<Self>, pid: u32, tty: Option<String>) {
        let generation = self.kill_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let terminal = Arc::clone(self);
        let tracker = Arc::clone(&self.grace);
        let thread_tracker = Arc::clone(&tracker);
        let start_ticks = self.start_ticks.clone();
        let delay = self.kill_grace;
        tracker.arm();
        let spawned = std::thread::Builder::new()
            .name("awui-terminal-grace".to_string())
            .spawn(move || {
                std::thread::sleep(delay);
                if terminal.kill_generation.load(Ordering::SeqCst) == generation {
                    terminal.kill_shell_group(pid, tty.as_deref(), start_ticks.as_deref());
                }
                thread_tracker.disarm();
            });
        if spawned.is_err() {
            tracker.disarm();
        }
    }

    #[cfg(unix)]
    fn kill_shell_group(&self, pid: u32, tty: Option<&str>, start_ticks: Option<&str>) {
        if self.has_exited() {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            // Only the shell that was started: on Linux its start time must still
            // match. No recorded one means the number may be a stranger's.
            let Some(expected) = start_ticks else {
                return;
            };
            if crate::terminal_sweep::start_ticks_of(pid).as_deref() != Some(expected) {
                return;
            }
        }
        let options = crate::terminal_sweep::SweepOptions {
            tty: tty.map(str::to_string),
            exited_at: None,
            start_ticks: start_ticks.map(str::to_string),
        };
        // The shell's own group must still be a group of its session.
        if !crate::terminal_sweep::session_groups(pid, &options).contains(&pid) {
            return;
        }
        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };
        if unsafe { libc::kill(-pgid, libc::SIGKILL) } != 0 {
            // Nothing was signalled: close what the PTY still holds.
            self.kill_child();
        }
    }

    /// An exited shell keeps its replay; when that minute is over, hang up what
    /// its session still holds and forget the record. Never SIGKILLs: the pid
    /// may be a stranger's by then.
    fn schedule_eviction(self: &Arc<Self>, registry: Weak<Registry>, delay: Duration) {
        let terminal = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("awui-terminal-evict".to_string())
            .spawn(move || {
                if terminal.wait_for_eviction(delay) {
                    return;
                }
                terminal.evict(&registry);
            });
    }

    /// True when a close cancelled the wait instead of letting it time out.
    fn wait_for_eviction(&self, delay: Duration) -> bool {
        let Ok(cancelled) = self.evict.cancelled.lock() else {
            return true;
        };
        if *cancelled {
            return true;
        }
        let (cancelled, _) = self
            .evict
            .changed
            .wait_timeout(cancelled, delay)
            .unwrap_or_else(|error| error.into_inner());
        *cancelled
    }

    fn evict(self: &Arc<Self>, registry: &Weak<Registry>) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        let Some(registry) = registry.upgrade() else {
            return;
        };
        let removed = match registry.by_id.lock() {
            Ok(mut shells) => {
                let same = shells.get(&self.id).is_some_and(|shell| Arc::ptr_eq(shell, self));
                if same {
                    shells.remove(&self.id);
                }
                same
            }
            Err(_) => false,
        };
        if !removed {
            return;
        }
        #[cfg(unix)]
        if let Some(pid) = self.pid.filter(|pid| *pid > 1) {
            crate::terminal_sweep::hang_up_session(
                pid,
                &crate::terminal_sweep::SweepOptions {
                    // macOS cannot name an exited shell's session: no tty to ask.
                    tty: None,
                    exited_at: self.exited_at(),
                    start_ticks: self.start_ticks.clone(),
                },
            );
        }
        self.stop_reader();
        self.close_writer();
        self.close_master();
    }
}

/// The default interactive shell. Windows has no `$SHELL`: the system's ComSpec
/// (the console) is the explicit shell, with PowerShell as the fallback; Unix
/// keeps the person's `$SHELL` or `/bin/sh`. Never a caller-chosen command.
#[cfg(not(windows))]
fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string())
}

#[cfg(windows)]
fn default_shell() -> String {
    std::env::var("ComSpec")
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .or_else(|| std::env::var("COMSPEC").ok().filter(|shell| !shell.trim().is_empty()))
        .unwrap_or_else(|| "powershell.exe".to_string())
}

#[cfg(unix)]
fn start_ticks_for(pid: Option<u32>) -> Option<String> {
    pid.filter(|pid| *pid > 1)
        .and_then(crate::terminal_sweep::start_ticks_of)
}

#[cfg(not(unix))]
fn start_ticks_for(_pid: Option<u32>) -> Option<String> {
    None
}

/// A second descriptor for the reader, with CLOEXEC so harness children never
/// inherit the PTY master (the persona's own process table stays its own).
#[cfg(unix)]
fn duplicate_pty_fd(master: &(dyn MasterPty + Send)) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let raw = master
        .as_raw_fd()
        .ok_or_else(|| std::io::Error::other("the PTY reports no descriptor"))?;
    let duplicated = unsafe { libc::fcntl(raw, libc::F_DUPFD_CLOEXEC, 0) };
    if duplicated < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(duplicated) })
}

#[cfg(unix)]
fn spawn_unix_reader(
    terminal: &Arc<Terminal>,
    fd: std::os::fd::OwnedFd,
    wake: std::os::unix::net::UnixStream,
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let terminal = Arc::clone(terminal);
    std::thread::Builder::new()
        .name("awui-terminal-reader".to_string())
        .spawn(move || {
            let pty_fd = fd.as_raw_fd();
            let wake_fd = wake.as_raw_fd();
            let mut buffer = [0u8; 8192];
            loop {
                let mut polled = [
                    libc::pollfd { fd: pty_fd, events: libc::POLLIN, revents: 0 },
                    libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 },
                ];
                let ready = unsafe { libc::poll(polled.as_mut_ptr(), 2, -1) };
                if ready < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                // The stop side is a socket pair: shutdown wakes the poll even
                // while a background job still holds the slave open.
                if polled[1].revents != 0 {
                    break;
                }
                if polled[0].revents == 0 {
                    continue;
                }
                let read = unsafe { libc::read(pty_fd, buffer.as_mut_ptr().cast(), buffer.len()) };
                if read > 0 {
                    terminal.publish(&buffer[..read as usize]);
                    continue;
                }
                if read == 0 {
                    break;
                }
                match std::io::Error::last_os_error().kind() {
                    std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock => continue,
                    _ => break,
                }
            }
            terminal.reader_stop.done.store(true, Ordering::SeqCst);
        })
        .map(|_| ())
}

#[cfg(not(unix))]
fn spawn_portable_reader(
    terminal: &Arc<Terminal>,
    mut reader: Box<dyn std::io::Read + Send>,
    _wake: (),
) -> std::io::Result<()> {
    let terminal = Arc::clone(terminal);
    std::thread::Builder::new()
        .name("awui-terminal-reader".to_string())
        .spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => terminal.publish(&buffer[..read]),
                    Err(_) => break,
                }
            }
            terminal.reader_stop.done.store(true, Ordering::SeqCst);
        })
        .map(|_| ())
}

/// Every shell this process keeps, one per create.
#[derive(Debug)]
pub struct Terminals {
    registry: Arc<Registry>,
    grace: Arc<Grace>,
    kill_grace: Duration,
    replay_keep: Duration,
}

impl Default for Terminals {
    fn default() -> Self {
        Self::new()
    }
}

impl Terminals {
    pub fn new() -> Self {
        Self::with_timings(DEFAULT_KILL_GRACE, DEFAULT_REPLAY_KEEP)
    }

    /// The reference's two clocks, injectable so tests need not wait three
    /// seconds or a minute.
    pub fn with_timings(kill_grace: Duration, replay_keep: Duration) -> Self {
        Self {
            registry: Arc::new(Registry::default()),
            grace: Arc::new(Grace::default()),
            kill_grace,
            replay_keep,
        }
    }

    pub fn kill_grace(&self) -> Duration {
        self.kill_grace
    }

    pub fn replay_keep(&self) -> Duration {
        self.replay_keep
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

    /// The lifecycle tests choose their shell explicitly; the HTTP route never does.
    #[doc(hidden)]
    pub fn create_with_shell(
        &self,
        workspace_id: &str,
        cwd: &std::path::Path,
        cols: u16,
        rows: u16,
        shell: &str,
    ) -> Result<Arc<Terminal>, TerminalError> {
        self.create_with_environment(workspace_id, cwd, cols, rows, Some(shell.to_string()), None, false)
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
        if let Ok(openings) = self.registry.openings.lock() {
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
            .registry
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
        if let Ok(mut openings) = self.registry.openings.lock() {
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
        let shell = match shell {
            Some(shell) if !shell.trim().is_empty() => shell,
            _ => default_shell(),
        };
        let mut command = CommandBuilder::new(shell);
        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        if let Some(home) = home {
            command.env("HOME", home);
        }
        #[cfg(unix)]
        if interactive {
            // A linked target's shell is explicit; an ordinary terminal becomes
            // interactive because the PTY is its controlling terminal.
            command.arg("-i");
        }
        #[cfg(not(unix))]
        let _ = interactive;
        awui_core::platform::let_children_take_ctrl_c();
        let mut child = pair.slave.spawn_command(command).map_err(|error| TerminalError {
            status: 500,
            code: "terminal_failed",
            message: format!("The shell could not start: {error}"),
        })?;
        let pid = child.process_id();
        let killer = child.clone_killer();
        drop(pair.slave);
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                let _ = child.kill();
                return Err(TerminalError {
                    status: 500,
                    code: "terminal_failed",
                    message: format!("The shell could not start: {error}"),
                });
            }
        };
        let (reader_stop, reader_wake) = match ReaderStop::pair() {
            Ok(pair) => pair,
            Err(error) => {
                let _ = child.kill();
                return Err(TerminalError {
                    status: 500,
                    code: "terminal_failed",
                    message: format!("The shell could not start: {error}"),
                });
            }
        };
        #[cfg(unix)]
        let reader_fd = match duplicate_pty_fd(pair.master.as_ref()) {
            Ok(fd) => fd,
            Err(error) => {
                let _ = child.kill();
                return Err(TerminalError {
                    status: 500,
                    code: "terminal_failed",
                    message: format!("The shell could not start: {error}"),
                });
            }
        };
        #[cfg(not(unix))]
        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                let _ = child.kill();
                return Err(TerminalError {
                    status: 500,
                    code: "terminal_failed",
                    message: format!("The shell could not start: {error}"),
                });
            }
        };
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let terminal = Arc::new(Terminal {
            id: terminal_id(),
            workspace_id: workspace_id.to_string(),
            pid,
            start_ticks: start_ticks_for(pid),
            writer: Mutex::new(writer),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            reader_stop,
            replay: Mutex::new(Vec::new()),
            exit_code: Mutex::new(None),
            exited: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            exited_at: Mutex::new(None),
            evict: EvictState::default(),
            kill_generation: AtomicU64::new(0),
            kill_grace: self.kill_grace,
            grace: Arc::clone(&self.grace),
            tx: tx.clone(),
        });
        // The PTY reader is blocking: its own thread reads, remembers, and broadcasts.
        #[cfg(unix)]
        let reader_spawned = spawn_unix_reader(&terminal, reader_fd, reader_wake);
        #[cfg(not(unix))]
        let reader_spawned = spawn_portable_reader(&terminal, reader, reader_wake);
        if let Err(error) = reader_spawned {
            let _ = child.kill();
            return Err(TerminalError {
                status: 500,
                code: "terminal_failed",
                message: format!("The shell could not start: {error}"),
            });
        }
        // The child's exit is one event: a client stops drawing a shell that is gone.
        let registry = Arc::downgrade(&self.registry);
        let replay_keep = self.replay_keep;
        let exit_terminal = Arc::clone(&terminal);
        let waited = std::thread::Builder::new()
            .name("awui-terminal-wait".to_string())
            .spawn(move || {
                let status = child.wait().ok().map(|status| status.exit_code() as i32);
                let ended_at = now_ms();
                // The exit is the last event: what the shell printed can still sit in the PTY, so let the reader
                // drain it first. A background job can hold the slave open for ever, hence the bound.
                let drained_by = std::time::Instant::now() + EXIT_DRAIN;
                while !exit_terminal.reader_stop.done.load(Ordering::SeqCst) && std::time::Instant::now() < drained_by {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if let Ok(mut code) = exit_terminal.exit_code.lock() {
                    *code = Some(status);
                }
                if let Ok(mut at) = exit_terminal.exited_at.lock() {
                    *at = Some(ended_at);
                }
                exit_terminal.exited.store(true, Ordering::SeqCst);
                let _ = exit_terminal.tx.send(TerminalEvent::Exit(status));
                exit_terminal.schedule_eviction(registry, replay_keep);
            });
        if let Err(error) = waited {
            terminal.stop_reader();
            terminal.kill_child();
            return Err(TerminalError {
                status: 500,
                code: "terminal_failed",
                message: format!("The shell could not start: {error}"),
            });
        }
        if let Ok(mut shells) = self.registry.by_id.lock() {
            shells.insert(terminal.id.clone(), Arc::clone(&terminal));
        }
        Ok(terminal)
    }

    #[doc(hidden)]
    pub fn count_for_test(&self) -> usize {
        self.registry.by_id.lock().map(|shells| shells.len()).unwrap_or(0)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Terminal>> {
        self.registry.by_id.lock().ok()?.get(id).cloned()
    }

    /// Forget a shell, hanging it up first: a removed shell has no owner, so it
    /// must not outlive the client that dropped it. Closing twice is harmless.
    pub fn remove(&self, id: &str) -> bool {
        let gone = self
            .registry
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
            .registry
            .by_id
            .lock()
            .map(|shells| shells.values().cloned().collect())
            .unwrap_or_default();
        for shell in shells {
            shell.close();
        }
        if let Ok(mut shells) = self.registry.by_id.lock() {
            shells.clear();
        }
        if let Ok(mut openings) = self.registry.openings.lock() {
            openings.clear();
        }
    }

    /// Resolves once every armed SIGKILL has fired or been cancelled, so a server
    /// that is shutting down can wait out the grace before it exits. Bounded by
    /// the grace itself (plus a little), never by a hung timer.
    pub async fn drain(&self) {
        let deadline = tokio::time::Instant::now() + self.kill_grace + Duration::from_millis(500);
        while !self.grace.idle() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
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

    fn stand_in(replay: Vec<u8>) -> Arc<Terminal> {
        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let (tx, _) = broadcast::channel(4);
        Arc::new(Terminal {
            id: "t".into(),
            workspace_id: "w".into(),
            pid: None,
            start_ticks: None,
            writer: Mutex::new(Box::new(std::io::sink())),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(Box::new(NoKiller)),
            reader_stop: ReaderStop::stopped(),
            replay: Mutex::new(replay),
            exit_code: Mutex::new(None),
            exited: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            exited_at: Mutex::new(None),
            evict: EvictState::default(),
            kill_generation: AtomicU64::new(0),
            kill_grace: DEFAULT_KILL_GRACE,
            grace: Arc::new(Grace::default()),
            tx,
        })
    }

    #[test]
    fn replay_never_exceeds_the_chunk() {
        let terminal = stand_in(vec![b'x'; 200_000]);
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
