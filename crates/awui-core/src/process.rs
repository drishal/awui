//! Bounded trusted-CLI execution: no shell, closed stdin, capped pipes, and a deadline that
//! includes descendants. Harness and installer commands run only directly chosen executables.
use std::io::{Read, Result as IoResult};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// One pipe can't retain more than this without dropping later bytes.
pub const MAX_OUTPUT: usize = 256 * 1024;

/// A raw child output, with the same 256 KiB cap per stream on success and failure.
pub fn bounded(program: &Path, args: &[String], timeout: Duration) -> Result<Output, String> {
    bounded_with_environment(program, args, timeout, std::env::vars())
}

/// The same deadline and stream caps, with the adapter's saved variables applied over its
/// inherited working environment. No harness account file is read or written by this helper.
pub fn bounded_with_environment(program: &Path, args: &[String], timeout: Duration, environment: impl IntoIterator<Item = (String, String)>) -> Result<Output, String> {
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(environment).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)] {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| format!("Cannot run {}: {error}", program.display()))?;
    let mut out = child.stdout.take().ok_or_else(|| "missing child stdout".to_string())?;
    let mut err = child.stderr.take().ok_or_else(|| "missing child stderr".to_string())?;
    fn read(pipe: &mut dyn Read) -> IoResult<Vec<u8>> {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            match pipe.read(&mut buffer)? {
                0 => break,
                count => {
                    let room = MAX_OUTPUT.saturating_sub(kept.len());
                    kept.extend_from_slice(&buffer[..count.min(room)]);
                }
            }
        }
        Ok(kept)
    }
    let (status, output) = std::thread::scope(|scope| -> Result<_, String> {
        let left = scope.spawn(|| read(&mut out));
        let right = scope.spawn(|| read(&mut err));
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                Ok(None) => {
                    kill_descendants(child.id());
                    let _ = child.wait();
                    let _ = left.join();
                    let _ = right.join();
                    return Err(format!("{} did not finish in time", program.display()));
                }
                Err(error) => { kill_descendants(child.id()); let _ = child.wait(); return Err(format!("child status failed: {error}")); }
            }
        };
        let result = left.join().map_err(|_| "output reader panicked".to_string())?.map_err(|error| error.to_string())?;
        let errors = right.join().map_err(|_| "stderr reader panicked".to_string())?.map_err(|error| error.to_string())?;
        Ok((status, Output { status, stdout: result, stderr: errors }))
    })?;
    let (_, output) = (status, output);
    Ok(output)
}

#[cfg(unix)]
fn kill_descendants(pid: u32) {
    // command.process_group(0) puts this child, and no other user process, in this group.
    unsafe { libc::kill(-i32::try_from(pid).unwrap_or(1), libc::SIGKILL); }
}
#[cfg(not(unix))]
fn kill_descendants(pid: u32) {
    let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).status();
}

/// Ask an interactive recorder to flush its stream; its owner still enforces the stop deadline.
#[cfg(unix)]
pub fn interrupt(pid: u32) {
    // SAFETY: kill only sends SIGINT to the direct recorder child identified by spawn.
    if let Ok(pid) = i32::try_from(pid) { unsafe { libc::kill(pid, libc::SIGINT); } }
}
/// Windows has no POSIX interrupt; the recorder's deadline and kill still apply.
#[cfg(not(unix))]
pub fn interrupt(_pid: u32) {}

/// Run a slow synchronous call (a harness starting, a prompt it has to accept) from async code without
/// holding up the runtime: the other tasks on this worker move to another thread first. Without it one
/// harness taking seconds to open stalled every unrelated request that shared its worker.
/// Outside a runtime, and on the single-threaded one most tests use, it just runs.
pub fn blocking<T>(work: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// Start a long-lived child from the one thread that never ends. Linux ties a child's "parent died"
/// signal (`PR_SET_PDEATHSIG`) to the *thread* that started it, not to the process, and tokio retires
/// an idle blocking thread after ten seconds. Grok sets that signal for itself, so a chat opened from
/// a pool thread lost its agent a few seconds after the first answer; any CLI may do the same.
pub fn on_spawner<T: Send + 'static>(start: impl FnOnce() -> T + Send + 'static) -> T {
    type Job = Box<dyn FnOnce() + Send>;
    static SPAWNER: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    let spawner = SPAWNER.get_or_init(|| {
        let (jobs, queue) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new().name("awui-spawner".to_string()).spawn(move || {
            for job in queue {
                // One caller's panic is its own: the thread every later child depends on goes on.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        }).expect("the spawner thread starts");
        jobs
    });
    let (answer, answered) = std::sync::mpsc::sync_channel(1);
    spawner.send(Box::new(move || { let _ = answer.send(start()); })).expect("the spawner thread lives as long as the process");
    answered.recv().expect("starting a child does not panic")
}

/// `Command::spawn`, from that thread.
pub fn spawn_kept(mut command: std::process::Command) -> std::io::Result<std::process::Child> {
    on_spawner(move || command.spawn())
}

/// How long a terminated owned group gets to leave after SIGTERM before SIGKILL.
const GROUP_GRACE: Duration = Duration::from_secs(3);

/// A harness child in its own process group (POSIX), so disposal reaches the MCP and shell
/// descendants it started. The guard owns the group through kills, exits and Drop.
#[derive(Debug)]
pub struct OwnedChild {
    child: std::sync::Mutex<Option<std::process::Child>>,
    /// The group id (the leader's pid), when POSIX gave the child a private group; 0 once it is empty, since
    /// the system may give the number to someone else then.
    group: std::sync::atomic::AtomicI32,
    /// The leader was seen gone and its group was told to follow.
    exited: std::sync::atomic::AtomicBool,
}

impl OwnedChild {
    /// Spawn `command` in a private process group on Unix, from the permanent spawner thread.
    pub fn spawn(mut command: std::process::Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = spawn_kept(command)?;
        #[cfg(unix)]
        let group = i32::try_from(child.id()).unwrap_or(0);
        #[cfg(not(unix))]
        let group = 0;
        Ok(Self { child: std::sync::Mutex::new(Some(child)), group: group.into(), exited: false.into() })
    }

    pub fn id(&self) -> Option<u32> {
        self.child.lock().ok().and_then(|held| held.as_ref().map(|child| child.id()))
    }

    /// Borrow the leader to take its pipes or read its status.
    pub fn with<R>(&self, read: impl FnOnce(&std::process::Child) -> R) -> Option<R> {
        self.child.lock().ok().and_then(|held| held.as_ref().map(read))
    }
    pub fn take_stdin(&self) -> Option<std::process::ChildStdin> {
        self.child.lock().ok().and_then(|mut held| held.as_mut().and_then(|child| child.stdin.take()))
    }
    pub fn take_stdout(&self) -> Option<std::process::ChildStdout> {
        self.child.lock().ok().and_then(|mut held| held.as_mut().and_then(|child| child.stdout.take()))
    }
    pub fn take_stderr(&self) -> Option<std::process::ChildStderr> {
        self.child.lock().ok().and_then(|mut held| held.as_mut().and_then(|child| child.stderr.take()))
    }

    pub fn try_wait(&self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let mut held = self.child.lock().unwrap_or_else(|error| error.into_inner());
        let Some(child) = held.as_mut() else { return Ok(None) };
        let status = child.try_wait()?;
        if status.is_some() {
            // The leader went on its own; inherited pipes held by its group must not survive it.
            if !self.exited.swap(true, Ordering::SeqCst) { self.signal_group(libc_term()); }
            if !self.group_alive() { self.group.store(0, Ordering::SeqCst); }
        }
        Ok(status)
    }

    /// Close stdin, TERM the group, wait up to the grace for it to go, then KILL survivors and reap the leader.
    pub fn terminate(&self) {
        if let Ok(mut held) = self.child.lock() {
            if let Some(child) = held.as_mut() { let _ = child.stdin.take(); }
            self.signal_group(libc_term());
            let deadline = Instant::now() + GROUP_GRACE;
            while self.group_alive() && Instant::now() < deadline {
                if let Some(child) = held.as_mut() { let _ = child.try_wait(); }
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.group_alive() { self.signal_group(libc_kill()); }
            if let Some(mut child) = held.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            // A group member that outlived the leader is gone after the kill above; confirm it.
            if self.group_alive() { self.signal_group(libc_kill()); }
            self.group.store(0, Ordering::SeqCst);
        }
    }

    fn signal_group(&self, signal: i32) {
        #[cfg(unix)]
        {
            let group = self.group.load(Ordering::SeqCst);
            if group > 1 && group != current_pgid() { unsafe { libc::kill(-group, signal); } }
        }
        #[cfg(not(unix))]
        { let _ = signal; }
    }

    fn group_alive(&self) -> bool {
        #[cfg(unix)]
        {
            let group = self.group.load(Ordering::SeqCst);
            group > 1 && group != current_pgid() && unsafe { libc::kill(-group, 0) } == 0
        }
        #[cfg(not(unix))]
        false
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) { self.terminate(); }
}

fn libc_term() -> i32 {
    #[cfg(unix)] { libc::SIGTERM }
    #[cfg(not(unix))] { 15 }
}
fn libc_kill() -> i32 {
    #[cfg(unix)] { libc::SIGKILL }
    #[cfg(not(unix))] { 9 }
}
#[cfg(unix)]
fn current_pgid() -> i32 { unsafe { libc::getpgrp() } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_are_started_by_one_thread_that_outlives_its_callers() {
        let id = || on_spawner(|| std::thread::current().id());
        let first = std::thread::spawn(id).join().unwrap();
        let second = std::thread::spawn(id).join().unwrap();
        assert_eq!(first, second);
        assert_ne!(first, std::thread::current().id());
    }

    /// What Grok does: a child that asks to be told when the thread that started it ends.
    #[cfg(unix)]
    #[test]
    fn owned_group_outlives_leader_and_is_drained() {
        use std::process::Command;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 30 & exit 0"]);
        let owned = OwnedChild::spawn(command).unwrap();
        // Wait for the leader to exit while its background child stays in the group.
        for _ in 0..100 {
            if owned.try_wait().ok().flatten().is_some() { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        let group = owned.group.load(Ordering::SeqCst);
        assert!(unsafe { libc::kill(-group, 0) } == 0, "the background child holds the group");
        owned.terminate();
        assert!(unsafe { libc::kill(-group, 0) } != 0, "the group is gone after terminate");
    }

    #[cfg(unix)]
    #[test]
    fn unrelated_group_survives_owned_terminate() {
        use std::process::Command;
        use std::os::unix::process::CommandExt;
        let mut other = Command::new("sleep");
        other.arg("30").process_group(0);
        let mut other = other.spawn().unwrap();
        let owned = OwnedChild::spawn({ let mut c = Command::new("sleep"); c.arg("30"); c }).unwrap();
        owned.terminate();
        assert!(other.try_wait().unwrap().is_none(), "a sibling group is untouched");
        let _ = other.kill(); let _ = other.wait();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_with_a_parent_death_signal_survives_the_thread_that_asked_for_it() {
        use std::os::unix::process::CommandExt;
        let mut child = std::thread::spawn(|| {
            let mut command = std::process::Command::new("sleep");
            command.arg("30");
            // SAFETY: prctl is async-signal-safe and touches only the new child.
            unsafe { command.pre_exec(|| { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM); Ok(()) }); }
            spawn_kept(command).unwrap()
        }).join().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let alive = child.try_wait().unwrap().is_none();
        let _ = child.kill();
        let _ = child.wait();
        assert!(alive);
    }
}
