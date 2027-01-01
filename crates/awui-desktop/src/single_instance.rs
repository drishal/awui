//! One desktop window per state folder. A second invocation sends an activation over a user-private channel instead of
//! opening another window: a Unix socket, or on Windows a loopback port whose number and one-run secret sit in the
//! private state folder. There the held lock on `desktop.lock` says who is first, and the system frees it after a crash.
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const MAX_ACTIVATION_BYTES: usize = 16 * 1024;

/// One request to focus the existing window, optionally at a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub argument: Option<String>,
}

/// Keeps the listener alive and removes its socket (or its port file) after the reader thread exits.
pub struct InstanceGuard {
    path: PathBuf,
    /// Windows: the held lock, freed once the port file is gone.
    _lock: Option<std::fs::File>,
    stop: Sender<()>,
    reader: Option<std::thread::JoinHandle<()>>,
}

/// Which invocation acquired the per-state-folder desktop channel.
pub enum Instance {
    First { guard: InstanceGuard, activations: Receiver<Activation> },
    AlreadyRunning,
}

/// Become the desktop's one listener, or activate the existing one. The next CLI
/// argument, if present, is sent as a bounded chat identifier.
pub fn acquire(state_dir: &Path) -> io::Result<Instance> {
    let argument = std::env::args().nth(1);
    #[cfg(unix)]
    return acquire_with_argument(state_dir, argument);
    #[cfg(not(unix))]
    {
        // Windows lets only the program in front hand the front over, and that is this one: the person just opened it.
        crate::native::let_others_come_forward();
        loopback::acquire_with_argument(state_dir, argument)
    }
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
                let accept = || {
                    let (stream, _address) = listener.accept()?;
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    Ok(stream)
                };
                listen_for_activations(accept, parse_activation, activations, stopped);
            })?;
            Ok(Instance::First { guard: InstanceGuard { path, _lock: None, stop, reader: Some(reader) }, activations: received })
        }
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            let mut stream = UnixStream::connect(&path)?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            stream.write_all(&encode_activation(argument.as_deref())?)?;
            stream.shutdown(std::net::Shutdown::Write)?;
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

fn encode_activation(argument: Option<&str>) -> io::Result<Vec<u8>> {
    let argument = argument.unwrap_or("");
    if argument.len() > MAX_ACTIVATION_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "activation argument is too long"));
    }
    // No shell or text protocol interprets the argument; its length makes newlines safe.
    Ok(format!("awui-activate\n{}\n{argument}", argument.len()).into_bytes())
}

fn listen_for_activations<S: Read>(accept: impl Fn() -> io::Result<S>, parse: impl Fn(&[u8]) -> Option<Activation>, activations: Sender<Activation>, stopped: Receiver<()>) {
    // The longest argument, its length line, and a secret before both.
    const MAX_MESSAGE_BYTES: u64 = MAX_ACTIVATION_BYTES as u64 + 256;
    loop {
        if stopped.try_recv().is_ok() {
            break;
        }
        match accept() {
            Ok(stream) => {
                let mut bytes = Vec::new();
                if stream.take(MAX_MESSAGE_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_MESSAGE_BYTES {
                    continue;
                }
                if let Some(activation) = parse(&bytes) {
                    if activations.send(activation).is_err() {
                        break;
                    }
                }
            }
            // Nonblocking accept keeps the one listener thread responsive to its guard's drop.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(error) if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => {}
            Err(_) => break,
        }
    }
}

fn parse_activation(bytes: &[u8]) -> Option<Activation> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rest = text.strip_prefix("awui-activate\n")?;
    let (length, argument) = rest.split_once('\n')?;
    let length: usize = length.parse().ok()?;
    if length != argument.len() || length > MAX_ACTIVATION_BYTES {
        return None;
    }
    Some(Activation { argument: (!argument.is_empty()).then(|| argument.to_string()) })
}

/// The Windows channel. It is plain std, so its tests run on every platform.
#[cfg(any(not(unix), test))]
mod loopback {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    /// How long a second launch waits for the first one to say which port it listens on.
    const SETTLE: Duration = Duration::from_secs(3);

    pub(super) fn acquire_with_argument(state_dir: &Path, argument: Option<String>) -> io::Result<Instance> {
        std::fs::create_dir_all(state_dir)?;
        let path = state_dir.join("desktop.port");
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(state_dir.join("desktop.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return activate(&path, argument.as_deref()),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let secret = format!("{:032x}", rand::random::<u128>());
        let fresh = state_dir.join("desktop.port.new");
        std::fs::write(&fresh, format!("{}\n{secret}", listener.local_addr()?.port()))?;
        std::fs::rename(&fresh, &path)?;
        let (activations, received) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let reader = std::thread::Builder::new().name("awui-desktop-activations".to_string()).spawn(move || {
            let accept = || {
                let (stream, _address) = listener.accept()?;
                // Windows hands the listener's own nonblocking mode to what it accepts.
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                Ok(stream)
            };
            // Any program on this computer can reach the port; only this account can read the secret.
            let parse = |bytes: &[u8]| bytes.strip_prefix(secret.as_bytes())?.strip_prefix(b"\n").and_then(parse_activation);
            listen_for_activations(accept, parse, activations, stopped);
        })?;
        Ok(Instance::First { guard: InstanceGuard { path, _lock: Some(lock), stop, reader: Some(reader) }, activations: received })
    }

    fn activate(path: &Path, argument: Option<&str>) -> io::Result<Instance> {
        let message = encode_activation(argument)?;
        let started = std::time::Instant::now();
        loop {
            // A port file can be missing (the first window is still starting) or left by a crash until it is replaced.
            let sent = send(path, &message);
            match sent {
                Ok(()) => return Ok(Instance::AlreadyRunning),
                Err(error) if started.elapsed() >= SETTLE => return Err(error),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn send(path: &Path, message: &[u8]) -> io::Result<()> {
        let written = std::fs::read_to_string(path)?;
        let (port, secret) = written.split_once('\n').ok_or(io::ErrorKind::InvalidData)?;
        let port: u16 = port.parse().map_err(|_| io::ErrorKind::InvalidData)?;
        let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(&[secret.as_bytes(), b"\n", message].concat())?;
        stream.shutdown(std::net::Shutdown::Write)
    }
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

#[cfg(test)]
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

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[test]
    fn a_stale_socket_is_removed_and_retaken() {
        let temporary = Temporary::new();
        UnixListener::bind(temporary.0.join("desktop.sock")).unwrap();
        let first = acquire_with_argument(&temporary.0, None).unwrap();
        assert!(matches!(first, Instance::First { .. }));
    }

    #[test]
    fn on_windows_a_second_acquirer_activates_the_first() {
        let temporary = Temporary::new();
        let (first, activations) = match loopback::acquire_with_argument(&temporary.0, None).unwrap() {
            Instance::First { guard, activations } => (guard, activations),
            Instance::AlreadyRunning => panic!("the first acquirer must listen"),
        };
        // Another program on this computer that finds the port but not the secret is ignored.
        let port: u16 = std::fs::read_to_string(temporary.0.join("desktop.port")).unwrap().lines().next().unwrap().parse().unwrap();
        let mut stranger = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stranger.write_all(b"guess\nawui-activate\n3\nbad").unwrap();
        drop(stranger);
        assert!(matches!(loopback::acquire_with_argument(&temporary.0, Some("chat-42".to_string())).unwrap(), Instance::AlreadyRunning));
        assert_eq!(activations.recv_timeout(Duration::from_secs(5)).unwrap(), Activation { argument: Some("chat-42".to_string()) });
        drop(first);
        assert!(!temporary.0.join("desktop.port").exists());
        assert!(matches!(loopback::acquire_with_argument(&temporary.0, None).unwrap(), Instance::First { .. }), "the next launch is first again");
    }

    #[test]
    fn on_windows_a_crashed_windows_port_file_is_replaced() {
        let temporary = Temporary::new();
        std::fs::write(temporary.0.join("desktop.port"), "1\nold").unwrap();
        assert!(matches!(loopback::acquire_with_argument(&temporary.0, None).unwrap(), Instance::First { .. }));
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
