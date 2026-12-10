//! Bounded trusted-CLI execution: no shell, closed stdin, capped pipes, and a deadline that
//! includes descendants. Harness and installer commands run only directly chosen executables.
use std::io::{Read, Result as IoResult};
use std::path::Path;
use std::process::{Command, Output, Stdio};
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
