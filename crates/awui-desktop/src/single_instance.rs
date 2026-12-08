//! One desktop window per state folder. A second invocation sends an activation
//! over a user-private Unix socket instead of opening another window.
#[cfg(unix)]
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
#[cfg(unix)]
use std::sync::mpsc;
#[cfg(unix)]
use std::time::Duration;

/// One request to focus the existing window, optionally at a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub argument: Option<String>,
}

/// Keeps the listening socket alive and removes it after the reader thread exits.
pub struct InstanceGuard {
    path: PathBuf,
    stop: Sender<()>,
    reader: Option<std::thread::JoinHandle<()>>,
}

/// Which invocation acquired the per-state-folder desktop channel.
pub enum Instance {
    First { guard: InstanceGuard, activations: Receiver<Activation> },
    AlreadyRunning,
}

/// Become the desktop's one listener, or activate the existing one. The next CLI
/// argument, if present, is sent as a bounded chat identifier. Windows is a TODO.
#[cfg(unix)]
pub fn acquire(state_dir: &Path) -> io::Result<Instance> {
    acquire_with_argument(state_dir, std::env::args().nth(1))
}

#[cfg(not(unix))]
pub fn acquire(_state_dir: &Path) -> io::Result<Instance> {
    // TODO: use a named mutex and an authenticated local Windows activation channel.
    Err(io::Error::new(io::ErrorKind::Unsupported, "desktop single-instance activation is not ported to Windows"))
}

#[cfg(unix)]
fn acquire_with_argument(state_dir: &Path, argument: Option<String>) -> io::Result<Instance> {
    std::fs::create_dir_all(state_dir)?;
    set_dir_private(state_dir);
    let path = state_dir.join("desktop.sock");
    match listen(&path) {
        Ok(listener) => {
            let (activations, received) = mpsc::channel();
            let (stop, stopped) = mpsc::channel();
            let reader = std::thread::Builder::new().name("awui-desktop-activations".to_string()).spawn(move || {
                listen_for_activations(listener, activations, stopped);
            })?;
            Ok(Instance::First { guard: InstanceGuard { path, stop, reader: Some(reader) }, activations: received })
        }
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            let mut stream = UnixStream::connect(&path)?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            write_activation(&mut stream, argument.as_deref())?;
            Ok(Instance::AlreadyRunning)
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn listen(path: &Path) -> io::Result<UnixListener> {
    match UnixListener::bind(path) {
        Ok(listener) => {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            Ok(listener)
        }
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            // A dead process can leave the node behind. Only a refused connection proves
            // it stale; permission errors and live listeners must never cause deletion.
            match UnixStream::connect(path) {
                Ok(_) => Err(error),
                Err(probe) if probe.kind() == io::ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(path)?;
                    listen(path)
                }
                Err(_) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn write_activation(stream: &mut UnixStream, argument: Option<&str>) -> io::Result<()> {
    const MAX_ACTIVATION_BYTES: usize = 16 * 1024;
    let argument = argument.unwrap_or("");
    if argument.len() > MAX_ACTIVATION_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "activation argument is too long"));
    }
    // No shell or text protocol interprets the argument; its length makes newlines safe.
    stream.write_all(format!("awui-activate\n{}\n{argument}", argument.len()).as_bytes())?;
    stream.flush()?;
    stream.shutdown(std::net::Shutdown::Write)
}

#[cfg(unix)]
fn listen_for_activations(listener: UnixListener, activations: Sender<Activation>, stopped: Receiver<()>) {
    loop {
        if stopped.try_recv().is_ok() {
            break;
        }
        match listener.accept() {
            Ok((stream, _address)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut bytes = Vec::new();
                if stream.take(16 * 1024 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > 16 * 1024 {
                    continue;
                }
                if let Some(activation) = parse_activation(&bytes) {
                    if activations.send(activation).is_err() {
                        break;
                    }
                }
            }
            // Nonblocking accept keeps the one listener thread responsive to its guard's drop.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

#[cfg(unix)]
fn parse_activation(bytes: &[u8]) -> Option<Activation> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rest = text.strip_prefix("awui-activate\n")?;
    let (length, argument) = rest.split_once('\n')?;
    let length: usize = length.parse().ok()?;
    if length != argument.len() {
        return None;
    }
    Some(Activation { argument: (!argument.is_empty()).then(|| argument.to_string()) })
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn set_dir_private(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    struct Temporary(PathBuf);

    impl Temporary {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("awui-desktop-instance-{}", rand::random::<u64>()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn a_second_acquirer_activates_the_first() {
        let temporary = Temporary::new();
        let (first, activations) = match acquire_with_argument(&temporary.0, None).unwrap() {
            Instance::First { guard, activations } => (guard, activations),
            Instance::AlreadyRunning => panic!("the first acquirer must listen"),
        };
        assert!(matches!(acquire_with_argument(&temporary.0, Some("chat-42".to_string())).unwrap(), Instance::AlreadyRunning));
        assert_eq!(activations.recv_timeout(Duration::from_secs(2)).unwrap(), Activation { argument: Some("chat-42".to_string()) });
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(temporary.0.join("desktop.sock")).unwrap().permissions().mode() & 0o777, 0o600);
        drop(first);
        assert!(!temporary.0.join("desktop.sock").exists());
    }

    #[test]
    fn a_stale_socket_is_removed_and_retaken() {
        let temporary = Temporary::new();
        UnixListener::bind(temporary.0.join("desktop.sock")).unwrap();
        let first = acquire_with_argument(&temporary.0, None).unwrap();
        assert!(matches!(first, Instance::First { .. }));
    }

    #[test]
    fn activation_arguments_are_not_a_line_protocol() {
        let argument = "é\nb;c=d";
        let encoded = format!("awui-activate\n{}\n{argument}", argument.len());
        let activation = parse_activation(encoded.as_bytes()).unwrap();
        assert_eq!(activation.argument.as_deref(), Some(argument));
        assert!(parse_activation(encoded.replacen(&argument.len().to_string(), &(argument.len() + 1).to_string(), 1).as_bytes()).is_none());
    }
}
