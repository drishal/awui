//! Bounded trusted-CLI execution: no shell, closed stdin, capped pipes, and a deadline that
//! includes descendants. Harness and installer commands run only directly chosen executables.
use std::io::{Read, Result as IoResult};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// One pipe can't retain more than this without dropping later bytes.
pub const MAX_OUTPUT: usize = 256 * 1024;

/// The file a program name starts. A bare name goes to the system's own search everywhere but Windows, where that
/// search finds only `.exe`: npm installs an agent as `<name>.cmd` beside a POSIX script of the same name, so the
/// folders of `path` are read here, in order, for a native program and then for a batch file. std quotes a batch
/// file's arguments itself, and refuses the ones `cmd` could not be given safely.
pub fn program(name: &str, path: Option<&str>) -> std::path::PathBuf {
    let given = std::path::PathBuf::from(name);
    if !cfg!(windows) { return given; }
    let runnable = |file: &Path| file.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ["exe", "com", "cmd", "bat"].iter().any(|known| ext.eq_ignore_ascii_case(known)));
    if runnable(&given) && given.components().count() > 1 { return given; }
    let named = |stem: &Path| {
        if runnable(stem) && stem.is_file() { return Some(stem.to_path_buf()); }
        ["exe", "com", "cmd", "bat"].iter().find_map(|ext| {
            let mut file = stem.as_os_str().to_owned();
            file.push(".");
            file.push(ext);
            Some(std::path::PathBuf::from(file)).filter(|file| file.is_file())
        })
    };
    if given.components().count() > 1 { return named(&given).unwrap_or(given); }
    let own = if path.is_none() { std::env::var("PATH").ok() } else { None };
    let Some(path) = path.or(own.as_deref()) else { return given };
    std::env::split_paths(path).filter(|dir| !dir.as_os_str().is_empty()).find_map(|dir| named(&dir.join(name))).unwrap_or(given)
}

/// A command for a program by name, found on the `PATH` it will itself be given, with no console window of its own:
/// a server started without one would otherwise flash a window for every child on Windows.
pub fn command(name: &str, env: &[(String, String)]) -> Command {
    let path = env.iter().rev().find(|(key, _)| key.eq_ignore_ascii_case("PATH")).map(|(_, value)| value.as_str());
    let mut command = Command::new(program(name, path));
    hide_window(&mut command);
    command
}

/// One line of a person's own, run by the host's shell: `/bin/sh`, or `cmd` on Windows.
pub fn shell_line(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = command(&std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_string()), &[]);
        // `/s` strips just the outer quotes, so cmd reads the line exactly as it was written.
        command.args(["/d", "/s", "/c"]).raw_arg(format!("\"{line}\""));
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(line);
        command
    }
}

/// A line written for one of the shells an answer's code block names. Windows has none of them: `bash` runs under
/// PowerShell and the rest under `cmd`, as the reference server does.
pub fn fence_shell(shell: &str, line: &str) -> Command {
    if cfg!(windows) {
        if shell != "bash" { return shell_line(line); }
        let mut command = command("powershell.exe", &[]);
        command.args(["-NoProfile", "-Command", line]);
        return command;
    }
    let mut command = Command::new(shell);
    command.arg("-c").arg(line);
    command
}

/// Start a console program without opening a console window for it (Windows only).
pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// `hide_window` for a command the async runtime starts.
pub fn hide_async_window(command: &mut tokio::process::Command) { hide_window(command.as_std_mut()); }

/// A raw child output, with the same 256 KiB cap per stream on success and failure.
pub fn bounded(program: &Path, args: &[String], timeout: Duration) -> Result<Output, String> {
    bounded_with_environment(program, args, timeout, crate::platform::environment())
}

/// The same deadline and stream caps, with the adapter's saved variables applied over its
/// inherited working environment. No harness account file is read or written by this helper.
pub fn bounded_with_environment(program: &Path, args: &[String], timeout: Duration, environment: impl IntoIterator<Item = (String, String)>) -> Result<Output, String> {
    let environment: Vec<(String, String)> = environment.into_iter().collect();
    let mut command = self::command(&program.to_string_lossy(), &environment);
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
    let _ = command("taskkill", &[]).args(["/PID", &pid.to_string(), "/T", "/F"]).status();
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
    /// Windows has no process groups: a job holds the child and everything it starts, and ending it ends them all.
    #[cfg(windows)]
    job: Option<job::Job>,
}

/// Whether `pid` is running, and when it started in hundredths of a second since 1970 (None where Windows will not
/// say, as for another user's process). None for a pid nothing runs under.
#[cfg(windows)]
pub fn running_since(pid: u32) -> Option<Option<f64>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain calls on a handle this function owns, and out-pointers to its own locals.
    unsafe {
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return (std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)).then_some(None);
        }
        let process = OwnedHandle::from_raw_handle(raw as _);
        let mut code = 0;
        // A process that ended stays openable while anyone holds a handle to it.
        if GetExitCodeProcess(process.as_raw_handle() as _, &mut code) != 0 && code != STILL_ACTIVE as u32 { return None; }
        let [mut born, mut ended, mut kernel, mut user]: [FILETIME; 4] = std::mem::zeroed();
        if GetProcessTimes(process.as_raw_handle() as _, &mut born, &mut ended, &mut kernel, &mut user) == 0 { return Some(None); }
        let ticks = (u64::from(born.dwHighDateTime) << 32) | u64::from(born.dwLowDateTime);
        // FILETIME counts 100 ns from 1601.
        Some(Some((ticks.saturating_sub(116_444_736_000_000_000) / 100_000) as f64))
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;

    #[derive(Debug)]
    pub struct Job(OwnedHandle);

    impl Job {
        /// A job with `child` in it that ends with its last handle, so a server that crashes leaves no agent behind.
        /// None when the system refuses one; the child is then ended through `taskkill`.
        pub fn holding(child: &std::process::Child) -> Option<Self> {
            // SAFETY: plain calls on handles this process owns; the limits struct is the one the class names.
            unsafe {
                let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if raw.is_null() { return None; }
                let job = Self(OwnedHandle::from_raw_handle(raw as _));
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of_val(&limits) as u32;
                if SetInformationJobObject(raw, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) == 0 { return None; }
                (AssignProcessToJobObject(raw, child.as_raw_handle() as _) != 0).then_some(job)
            }
        }

        pub fn alive(&self) -> bool {
            // SAFETY: the accounting struct is the one the class names.
            unsafe {
                let mut counts: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                let size = std::mem::size_of_val(&counts) as u32;
                QueryInformationJobObject(self.0.as_raw_handle() as _, JobObjectBasicAccountingInformation, (&raw mut counts).cast(), size, std::ptr::null_mut()) != 0
                    && counts.ActiveProcesses > 0
            }
        }

        pub fn end(&self) {
            // SAFETY: ends only the processes in this job.
            unsafe { TerminateJobObject(self.0.as_raw_handle() as _, 1); }
        }
    }
}

impl OwnedChild {
    /// Spawn `command` in a private process group on Unix, from the permanent spawner thread.
    #[cfg_attr(not(unix), allow(unused_mut))]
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
        #[cfg(windows)]
        let job = job::Job::holding(&child);
        Ok(Self {
            child: std::sync::Mutex::new(Some(child)), group: group.into(), exited: false.into(),
            #[cfg(windows)]
            job,
        })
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
            #[cfg(windows)]
            if self.job.is_none() && let Some(child) = held.as_ref() { kill_descendants(child.id()); }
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
        // Windows has no signal to ask with: closing stdin was the request, and only the kill ends the tree.
        #[cfg(windows)]
        if signal == libc_kill() && let Some(job) = &self.job { job.end(); }
    }

    fn group_alive(&self) -> bool {
        #[cfg(unix)]
        {
            let group = self.group.load(Ordering::SeqCst);
            group > 1 && group != current_pgid() && unsafe { libc::kill(-group, 0) } == 0
        }
        #[cfg(windows)]
        { self.job.as_ref().is_some_and(job::Job::alive) }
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
