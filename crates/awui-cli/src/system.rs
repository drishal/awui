//! External process execution for service management, isolated from unit parsing.
//! No shell interprets service paths or flags. Tests can replace the executable
//! or run pure file operations, never the developer's systemd manager.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The user manager only; what it is asked to do is the caller's (service.rs installs, update.rs restarts).
pub trait SystemctlRunner {
    fn run(&self, arguments: &[&str]) -> Result<Output, String>;
}

/// The machine's configured `systemctl`, resolved through PATH like the TS installer.
pub struct ProcessSystemctl {
    program: PathBuf,
}

impl ProcessSystemctl {
    pub fn new(program: Option<&Path>) -> Self {
        Self { program: program.map_or_else(|| PathBuf::from("systemctl"), Path::to_path_buf) }
    }
}

impl SystemctlRunner for ProcessSystemctl {
    fn run(&self, arguments: &[&str]) -> Result<Output, String> {
        Command::new(&self.program)
            .args(arguments)
            .output()
            .map_err(|error| format!("cannot run {}: {error}", self.program.display()))
    }
}

/// The script records arguments without ever contacting the machine's systemd.
#[cfg(test)]
pub(crate) struct FakeSystemctl {
    pub calls: std::sync::Mutex<Vec<Vec<String>>>,
    pub fail: bool,
}

#[cfg(test)]
impl SystemctlRunner for FakeSystemctl {
    fn run(&self, arguments: &[&str]) -> Result<Output, String> {
        self.calls.lock().map_err(|error| error.to_string())?.push(arguments.iter().map(|arg| (*arg).to_string()).collect());
        if self.fail {
            return Err("test systemctl is unavailable".into());
        }
        // Constructing Output directly is platform-specific; only successful status matters here.
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            Ok(Output { status: std::process::ExitStatus::from_raw(0), stdout: Vec::new(), stderr: Vec::new() })
        }
        #[cfg(not(unix))]
        {
            Command::new("systemctl").arg("--version").output().map_err(|error| error.to_string())
        }
    }
}
