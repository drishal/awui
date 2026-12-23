//! The lifecycle around a real PTY (`src/server/terminal.ts` + `session-sweep.ts`):
//! closing a terminal hangs up what its shell started, with a real shell — a
//! plain background job goes, a nohup'd one and one that left the session by
//! itself (setsid) are not touched, and only the shell's own group is ever
//! killed. A shell that ignores the hang-up is killed after the grace, which
//! shutdown waits out; an exited shell keeps its replay for its keep window and
//! is then evicted by a hang-up, never a SIGKILL. Everything started here is
//! killed and waited for afterwards, whatever the test did.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use awui_http::terminal::{DEFAULT_KILL_GRACE, DEFAULT_REPLAY_KEEP, Terminal, Terminals};
use awui_http::terminal_sweep::{SweepOptions, hang_up_session, session_groups, start_ticks_of};

const WAIT: Duration = Duration::from_secs(8);
const KILL_GRACE: Duration = Duration::from_millis(250);

fn until<T>(timeout: Duration, mut read: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for the condition");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn has_command(name: &str) -> bool {
    std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {name}"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// A scratch folder plus everything started for one test, killed and reaped on
/// drop. A pid is tracked with the start time it had, so a recycled pid is a
/// stranger and is left alone.
struct Scratch {
    dir: PathBuf,
    tracked: Mutex<Vec<(u32, Option<String>)>>,
    children: Mutex<Vec<std::process::Child>>,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "awui-terminal-lifecycle-{name}-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        Self { dir, tracked: Mutex::new(Vec::new()), children: Mutex::new(Vec::new()) }
    }

    fn dir(&self) -> &Path {
        &self.dir
    }

    fn pid_file(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.pid"))
    }

    fn read_pid(&self, name: &str) -> Option<u32> {
        let text = std::fs::read_to_string(self.pid_file(name)).ok()?;
        let pid = text.trim().parse::<u32>().ok()?;
        (pid > 1).then_some(pid)
    }

    fn track(&self, pid: u32) {
        let ticks = start_ticks_of(pid);
        if let Ok(mut tracked) = self.tracked.lock() {
            tracked.push((pid, ticks));
        }
    }

    fn wait_pid(&self, name: &str) -> u32 {
        let pid = until(WAIT, || self.read_pid(name));
        self.track(pid);
        pid
    }

    /// A fixture outside awui in a session of its own, so a sweep that only
    /// knows the server's session cannot claim it.
    fn spawn_detached(&self, program: &Path, args: &[&str]) -> u32 {
        use std::os::unix::process::CommandExt;
        let mut command = std::process::Command::new(program);
        command
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // setsid() in the child makes it its own session and group leader, the
        // same shape a shell gets from a PTY.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        // Another test forking while this fixture was being written holds it open for writing
        // until its own exec, and the kernel answers "text file busy" for that moment.
        let deadline = std::time::Instant::now() + WAIT;
        let child = loop {
            match command.spawn() {
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                spawned => break spawned.expect("a detached fixture"),
            }
        };
        let pid = child.id();
        self.track(pid);
        if let Ok(mut children) = self.children.lock() {
            children.push(child);
        }
        pid
    }

    fn spawn_detached_sleep(&self, seconds: u32) -> u32 {
        let seconds = seconds.to_string();
        self.spawn_detached(Path::new("sleep"), &[seconds.as_str()])
    }

    fn wait_detached(&self, pid: u32) {
        until(WAIT, || (!alive(pid)).then_some(()));
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(mut children) = self.children.lock() {
            for mut child in children.drain(..) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        let tracked = self
            .tracked
            .lock()
            .map(|mut tracked| std::mem::take(&mut *tracked))
            .unwrap_or_default();
        for (pid, ticks) in &tracked {
            // Only the very process that was recorded: a reused pid is a stranger's.
            if let Some(expected) = ticks.as_deref()
                && start_ticks_of(*pid).as_deref() != Some(expected)
            {
                continue;
            }
            unsafe {
                libc::kill(-(*pid as i32), libc::SIGKILL);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && tracked.iter().any(|(pid, _)| alive(*pid)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Alive and not a zombie (a killed orphan lingers as one where init does not
/// reap it promptly).
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close) = stat.rfind(')') else {
        return false;
    };
    stat.get(close + 2..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|state| state != 'Z')
}

#[cfg(not(target_os = "linux"))]
fn alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

fn open(terminals: &Terminals, directory: &Path, shell: &str) -> Arc<Terminal> {
    terminals
        .create_with_shell("w-lifecycle", directory, 100, 30, shell)
        .expect("a PTY for this test")
}

fn type_line(terminal: &Terminal, line: &str) {
    terminal
        .write(format!("{line}\n").as_bytes())
        .expect("write one line into the shell");
}

/// A background job whose pid goes to a file: the shell's `$!` is not the job's
/// pid when setsid forks, so the inner shell writes its own pid and execs.
fn job(scratch: &Scratch, name: &str, seconds: u32, prefix: &str) -> String {
    format!(
        "{prefix}sh -c 'echo $$ > {}; exec sleep {seconds}' >/dev/null 2>&1 &",
        scratch.pid_file(name).display()
    )
}

fn sh() -> &'static str {
    "/bin/sh"
}

#[test]
fn the_reference_clocks_are_three_seconds_and_sixty_seconds() {
    let terminals = Terminals::new();
    assert_eq!(DEFAULT_KILL_GRACE, Duration::from_secs(3));
    assert_eq!(DEFAULT_REPLAY_KEEP, Duration::from_secs(60));
    assert_eq!(terminals.kill_grace(), DEFAULT_KILL_GRACE);
    assert_eq!(terminals.replay_keep(), DEFAULT_REPLAY_KEEP);
}

#[cfg(target_os = "linux")]
#[test]
fn closing_hangs_up_a_plain_job_but_not_nohup_or_setsid() {
    if !has_command("nohup") || !has_command("setsid") {
        return;
    }
    let scratch = Scratch::new("plain");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, &job(&scratch, "plain", 300, ""));
    type_line(&terminal, &job(&scratch, "nohup", 301, "nohup "));
    type_line(&terminal, &job(&scratch, "setsid", 302, "setsid "));
    let plain = scratch.wait_pid("plain");
    let nohup = scratch.wait_pid("nohup");
    let setsid = scratch.wait_pid("setsid");
    assert!(alive(plain) && alive(nohup) && alive(setsid), "the jobs start alive");

    terminals.remove(&terminal.id);
    until(Duration::from_secs(4), || (!alive(plain)).then_some(()));
    // Past the grace: nothing else is killed.
    std::thread::sleep(Duration::from_millis(700));
    assert!(!alive(plain), "a plain background job is hung up");
    assert!(alive(nohup), "nohup ignores SIGHUP on purpose, so it lives on");
    assert!(alive(setsid), "setsid left the shell's session, so it is untouched");
}

#[cfg(target_os = "linux")]
#[test]
fn bash_disown_alone_still_gets_the_hang_up() {
    let Some(bash) = ["/bin/bash", "/usr/bin/bash"].iter().find(|path| Path::new(path).is_file()) else {
        return;
    };
    if !has_command("nohup") {
        return;
    }
    let scratch = Scratch::new("disown");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), bash);
    type_line(&terminal, &job(&scratch, "plain", 300, ""));
    type_line(
        &terminal,
        &format!("{} disown -h", job(&scratch, "kept", 301, "nohup ")),
    );
    type_line(&terminal, &format!("{} disown", job(&scratch, "disowned", 302, "")));
    let plain = scratch.wait_pid("plain");
    let kept = scratch.wait_pid("kept");
    let disowned = scratch.wait_pid("disowned");

    terminals.remove(&terminal.id);
    until(Duration::from_secs(4), || (!alive(plain) && !alive(disowned)).then_some(()));
    std::thread::sleep(Duration::from_millis(700));
    assert!(alive(kept), "nohup says to ignore the hang-up, whatever the shell's job table says");
    assert!(!alive(plain));
    assert!(!alive(disowned), "disown alone only stops the shell forwarding it; awui hangs the session up itself");
}

#[cfg(target_os = "linux")]
#[test]
fn closing_after_the_shell_exited_hangs_up_its_jobs() {
    let scratch = Scratch::new("orphan");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, &job(&scratch, "orphan", 300, ""));
    let orphan = scratch.wait_pid("orphan");
    type_line(&terminal, "exit");
    until(WAIT, || terminal.has_exited().then_some(()));
    assert!(alive(orphan), "the shell does not hang its jobs up itself");

    terminals.remove(&terminal.id);
    until(Duration::from_secs(4), || (!alive(orphan)).then_some(()));
}

#[cfg(target_os = "linux")]
#[test]
fn an_expired_replay_hangs_up_leftovers_and_never_sigkills() {
    if !has_command("nohup") {
        return;
    }
    let scratch = Scratch::new("evict");
    let terminals = Terminals::with_timings(KILL_GRACE, Duration::from_millis(600));
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, &job(&scratch, "plain", 300, ""));
    type_line(&terminal, &job(&scratch, "kept", 301, "nohup "));
    let plain = scratch.wait_pid("plain");
    let kept = scratch.wait_pid("kept");
    type_line(&terminal, "printf 'replay-boundary\\n'");
    type_line(&terminal, "exit");
    until(WAIT, || terminal.has_exited().then_some(()));
    assert!(alive(plain) && alive(kept), "both jobs outlive the dash-like exit");

    // Before the keep boundary the record and its replay are still there.
    let record = terminals.get(&terminal.id).expect("the exited shell keeps its replay");
    assert_eq!(record.exit_code(), Some(0));
    assert!(
        String::from_utf8_lossy(&record.replay_bytes()).contains("replay-boundary"),
        "the replay is kept for a late viewer"
    );

    // At the boundary the record is evicted, and what its session still holds is
    // hung up. The nohup job survives: eviction never SIGKILLs.
    until(Duration::from_secs(4), || terminals.get(&terminal.id).is_none().then_some(()));
    until(Duration::from_secs(4), || (!alive(plain)).then_some(()));
    assert!(alive(kept), "a hang-up is sent, never SIGKILL, to an exited shell's leftover jobs");
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_kills_a_shell_that_ignores_the_hang_up_and_drain_waits() {
    let scratch = Scratch::new("stubborn");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(
        &terminal,
        &format!("trap '' HUP; echo $$ > {}", scratch.pid_file("stubborn").display()),
    );
    let shell = scratch.wait_pid("stubborn");
    assert_eq!(terminal.pid(), Some(shell), "the shell wrote its own pid");
    assert!(alive(shell));

    terminals.shutdown();
    terminals.drain().await;
    until(Duration::from_secs(2), || (!alive(shell)).then_some(()));
}

#[cfg(target_os = "linux")]
#[test]
fn shutdown_hangs_up_a_plain_job() {
    let scratch = Scratch::new("shutdown");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, &job(&scratch, "plain", 300, ""));
    let plain = scratch.wait_pid("plain");
    terminals.shutdown();
    until(Duration::from_secs(4), || (!alive(plain)).then_some(()));
}

#[test]
fn an_exited_shell_keeps_its_replay_until_the_keep_boundary() {
    let scratch = Scratch::new("keep");
    let terminals = Terminals::with_timings(KILL_GRACE, Duration::from_millis(500));
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, "printf 'replay-boundary\\n'");
    until(WAIT, || {
        String::from_utf8_lossy(&terminal.replay_bytes())
            .contains("replay-boundary")
            .then_some(())
    });
    type_line(&terminal, "exit");
    until(WAIT, || terminal.has_exited().then_some(()));

    let kept = terminals.get(&terminal.id).expect("kept before the boundary");
    assert_eq!(kept.exit_code(), Some(0));
    assert!(String::from_utf8_lossy(&kept.replay_bytes()).contains("replay-boundary"));
    // The boundary is measured from the exit: still inside it, the record stays.
    std::thread::sleep(Duration::from_millis(100));
    assert!(terminals.get(&terminal.id).is_some(), "still inside the keep window");
    until(Duration::from_secs(3), || terminals.get(&terminal.id).is_none().then_some(()));
}

#[cfg(target_os = "linux")]
#[test]
fn closing_stops_the_reader_even_while_a_job_holds_the_pty() {
    if !has_command("nohup") {
        return;
    }
    let scratch = Scratch::new("reader-stop");
    let terminals = Terminals::with_timings(KILL_GRACE, DEFAULT_REPLAY_KEEP);
    let terminal = open(&terminals, scratch.dir(), sh());
    type_line(&terminal, &job(&scratch, "holder", 300, "nohup "));
    let holder = scratch.wait_pid("holder");
    terminals.remove(&terminal.id);
    // The nohup job still holds the slave open, so a reader that only waited
    // for EOF would never end; the stop is what unblocks it.
    until(Duration::from_secs(2), || terminal.reader_finished().then_some(()));
    assert!(alive(holder), "the holder outlived the closed shell");
}

#[cfg(target_os = "linux")]
#[test]
fn a_reused_session_id_is_refused_when_the_start_time_differs() {
    let scratch = Scratch::new("ticks");
    let pid = scratch.spawn_detached_sleep(300);
    until(WAIT, || (!session_groups(pid, &SweepOptions::default()).is_empty()).then_some(()));
    let ticks = start_ticks_of(pid).expect("a Linux start time");
    assert!(ticks.chars().all(|digit| digit.is_ascii_digit()));
    let wrong = (ticks.parse::<u64>().expect("ticks are digits") + 1).to_string();

    // A process that has the pid now but started at another time is a stranger's.
    assert!(
        session_groups(pid, &SweepOptions { start_ticks: Some(wrong.clone()), ..SweepOptions::default() })
            .is_empty()
    );
    hang_up_session(pid, &SweepOptions { start_ticks: Some(wrong), ..SweepOptions::default() });
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(pid), "the stranger was not signalled");

    // The very process that was recorded is hung up.
    hang_up_session(pid, &SweepOptions { start_ticks: Some(ticks), ..SweepOptions::default() });
    scratch.wait_detached(pid);
}

#[cfg(target_os = "linux")]
#[test]
fn a_session_boundary_excludes_a_member_that_started_after_the_shell_exited() {
    let scratch = Scratch::new("exited-at");
    let pid = scratch.spawn_detached_sleep(300);
    until(WAIT, || (!session_groups(pid, &SweepOptions::default()).is_empty()).then_some(()));
    let now = now_ms();
    // As if the shell had exited a minute before this process started.
    assert!(
        session_groups(pid, &SweepOptions { exited_at: Some(now - 60_000), ..SweepOptions::default() })
            .is_empty()
    );
    assert_eq!(
        session_groups(pid, &SweepOptions { exited_at: Some(now + 5_000), ..SweepOptions::default() }),
        vec![pid]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn session_groups_never_lists_the_server_itself_or_init() {
    assert!(session_groups(std::process::id(), &SweepOptions::default()).is_empty());
    assert!(session_groups(999_999, &SweepOptions::default()).is_empty());
    assert!(session_groups(1, &SweepOptions::default()).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_name_with_spaces_and_parentheses_does_not_break_the_listing() {
    let Some(sleep) = command_path("sleep") else {
        return;
    };
    let scratch = Scratch::new("odd-name");
    let odd = scratch.dir().join("we) ird (n");
    std::fs::copy(&sleep, &odd).expect("a copy of sleep under an odd name");
    let detached = scratch.spawn_detached(&odd, &["300"]);
    until(WAIT, || (!session_groups(detached, &SweepOptions::default()).is_empty()).then_some(()));
    assert_eq!(session_groups(detached, &SweepOptions::default()), vec![detached]);
}

fn command_path(name: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {name}"))
        .output()
        .ok()?;
    let path = String::from_utf8(output.stdout).ok()?;
    let path = path.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}
