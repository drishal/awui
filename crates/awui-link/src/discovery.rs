//! Reachability hints, never trust decisions: Tailscale status supplies online addresses only.
//! The command runner is injected so tests never execute Tailscale or use a network.
//! The optional mDNS backend advertises only while its owner holds the registration guard.
use std::{collections::{BTreeMap, BTreeSet}, future::Future, net::IpAddr, pin::Pin, process::Stdio, sync::Arc, time::Duration};

use serde::Deserialize;
use thiserror::Error;
use tokio::process::Command;

pub const TAILSCALE_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_STATUS_BYTES: usize = 256 * 1024;
pub const LINK_PORT: u16 = 4784;
pub const MDNS_SERVICE_TYPE: &str = "_awui-link._tcp.local.";
pub const NEARBY_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_NEARBY_COMPUTERS: usize = 64;
const COMMAND: &str = "tailscale";
const COMMAND_ARGS: [&str; 2] = ["status", "--json"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredComputer {
    pub name: String,
    /// Literal tailnet IP and link port, not an arbitrary URL accepted from status.
    pub address: String,
}
impl DiscoveredComputer {
    pub fn new(name: impl Into<String>, address: impl Into<String>) -> Self { Self { name: name.into(), address: address.into() } }
}

/// Keep only bounded literal addresses, then make an answer independent of event ordering.
pub fn discovered_addresses(name: &str, addresses: impl IntoIterator<Item = IpAddr>, port: u16, limit: usize) -> Vec<DiscoveredComputer> {
    let addresses = addresses.into_iter().filter(|ip| !ip.is_loopback() && !ip.is_unspecified()).map(|ip| socket_address(ip, port)).collect::<BTreeSet<_>>();
    addresses.into_iter().take(limit).map(|address| DiscoveredComputer { name: name.to_string(), address }).collect()
}

/// A discovery answer stays independent of the TLS pin and linking-grant logic.
pub trait Discovery: Send + Sync {
    fn discover(&self) -> Pin<Box<dyn Future<Output = Result<Vec<DiscoveredComputer>, DiscoveryError>> + Send + '_>>;
}

/// Discovery sources may fail independently; a reachable source still returns its addresses.
pub struct Probes(pub Vec<Arc<dyn Discovery>>);
impl Discovery for Probes {
    fn discover(&self)->Pin<Box<dyn Future<Output=Result<Vec<DiscoveredComputer>,DiscoveryError>>+Send+'_>>{
        Box::pin(async move {
            let mut answers=Vec::new();let mut first_error=None;
            for probe in &self.0 {
                match probe.discover().await {
                    Ok(mut found)=>{answers.append(&mut found);}
                    Err(error)=>{first_error.get_or_insert(error);}
                }
            }
            if answers.is_empty() && let Some(error)=first_error{return Err(error)}
            answers.sort_by(|a,b|(&a.name,&a.address).cmp(&(&b.name,&b.address)));answers.dedup();
            answers.truncate(MAX_NEARBY_COMPUTERS);Ok(answers)
        })
    }
}

/// A link feature with no reachability source returns no hints rather than fabricating an address.
#[derive(Debug)]
pub struct NoDiscovery;
impl Discovery for NoDiscovery {
    fn discover(&self) -> Pin<Box<dyn Future<Output = Result<Vec<DiscoveredComputer>, DiscoveryError>> + Send + '_>> { Box::pin(async { Ok(Vec::new()) }) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearbyComputer {
    pub name: String,
    /// The identity comes from link.hello over an authenticated pairing connection.
    pub fingerprint: String,
    pub address: std::net::SocketAddr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessResult {
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProcessResult {
    pub fn success(stdout: Vec<u8>) -> Self { Self { status: Some(0), stdout, stderr: Vec::new() } }
}

/// A small process boundary lets discovery tests supply complete output, failures, and cap violations without spawning anything.
pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], timeout: Duration, output_cap: usize) -> Pin<Box<dyn Future<Output = Result<ProcessResult, DiscoveryError>> + Send + '_>>;
}

#[derive(Debug, Default)]
pub struct TokioCommandRunner;

impl CommandRunner for TokioCommandRunner {
    fn run(&self, program: &str, args: &[&str], timeout: Duration, output_cap: usize) -> Pin<Box<dyn Future<Output = Result<ProcessResult, DiscoveryError>> + Send + '_>> {
        let program = program.to_string();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        Box::pin(async move {
            // argv-only execution never invokes a shell. stderr stays out of error text because it can contain host or account details.
            let mut command = Command::new(&program);
            // CREATE_NO_WINDOW: the desktop app has no console, and Windows would open one for this child.
            #[cfg(windows)]
            command.creation_flags(0x0800_0000);
            let mut child = command.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn().map_err(|source| DiscoveryError::Spawn { program: program.clone(), source })?;
            match tokio::time::timeout(timeout, read_process(&mut child, output_cap)).await {
                Ok(result) => result,
                Err(_) => {
                    // Timeout kills through `kill_on_drop` even if another shutdown wakes first; reap before reporting.
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    Err(DiscoveryError::Timeout)
                }
            }
        })
    }
}

async fn read_process(child: &mut tokio::process::Child, output_cap: usize) -> Result<ProcessResult, DiscoveryError> {
    let stdout = limit_stdout(child.stdout.take(), output_cap);
    let stderr = limit_stderr(child.stderr.take(), output_cap);
    tokio::pin!(stdout, stderr);
    // Excess stdout only needs cap+1 bytes for a verdict; never drain further from the untrusted status stream.
    let (status, stdout) = tokio::join!(child.wait(), stdout);
    let (status, stdout) = match (status, stdout) {
        (Ok(_), Err(error)) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(error);
        }
        (Err(source), _) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(DiscoveryError::Wait(source));
        }
        (Ok(status), Ok(stdout)) => (status, stdout),
    };
    let _stderr = completed_stream(stderr).await;
    Ok(ProcessResult { status: status.code(), stdout, stderr: Vec::new() })
}

async fn completed_stream(result: impl Future<Output = Result<Vec<u8>, DiscoveryError>>) -> Vec<u8> {
    // A missing result indicates the cap was already reported; the caller's `?` preserves that refusal.
    result.await.unwrap_or_default()
}

type ProcessStreamResult = Result<Vec<u8>, DiscoveryError>;

async fn limit_stdout(reader: Option<tokio::process::ChildStdout>, output_cap: usize) -> ProcessStreamResult {
    let Some(reader) = reader else { return Ok(Vec::new()); };
    limit_reader(reader, output_cap).await
}

async fn limit_stderr(reader: Option<tokio::process::ChildStderr>, output_cap: usize) -> ProcessStreamResult {
    let Some(reader) = reader else { return Ok(Vec::new()); };
    limit_reader(reader, output_cap).await
}

async fn limit_reader(reader: impl tokio::io::AsyncRead + Unpin, output_cap: usize) -> ProcessStreamResult {
    use tokio::io::AsyncReadExt as _;
    tokio::pin!(reader);
    let mut output = Vec::with_capacity(output_cap.min(4096));
    let mut buffer = [0_u8; 8192];
    loop {
        let count = reader.read(&mut buffer).await.map_err(DiscoveryError::Read)?;
        if count == 0 { return Ok(output); }
        let room = output_cap.saturating_add(1).saturating_sub(output.len());
        output.extend_from_slice(&buffer[..count.min(room)]);
        if output.len() > output_cap { return Err(DiscoveryError::TooLarge); }
    }
}

#[derive(Debug)]
pub struct TailscaleProbe<R = TokioCommandRunner> {
    runner: R,
    timeout: Duration,
    output_cap: usize,
    link_port: u16,
}

impl Default for TailscaleProbe<TokioCommandRunner> {
    fn default() -> Self { Self::new(TokioCommandRunner) }
}

impl<R: CommandRunner> TailscaleProbe<R> {
    pub fn new(runner: R) -> Self { Self { runner, timeout: TAILSCALE_TIMEOUT, output_cap: MAX_STATUS_BYTES, link_port: LINK_PORT } }

    /// Smaller values are useful in tests; public bounds still only ever tighten the real probe.
    pub fn with_bounds(mut self, timeout: Duration, output_cap: usize, link_port: u16) -> Self {
        self.timeout = timeout.min(TAILSCALE_TIMEOUT);
        self.output_cap = output_cap.min(MAX_STATUS_BYTES);
        self.link_port = link_port;
        self
    }
}

impl<R: CommandRunner> Discovery for TailscaleProbe<R> {
    fn discover(&self) -> Pin<Box<dyn Future<Output = Result<Vec<DiscoveredComputer>, DiscoveryError>> + Send + '_>> {
        Box::pin(async move {
            let result = self.runner.run(COMMAND, &COMMAND_ARGS, self.timeout, self.output_cap).await?;
            if result.status != Some(0) { return Err(DiscoveryError::CommandFailed { status: result.status }); }
            // The cap is checked again at this boundary, so an injected runner cannot bypass it.
            if result.stdout.len() > self.output_cap { return Err(DiscoveryError::TooLarge); }
            let status: TailscaleStatus = serde_json::from_slice(&result.stdout).map_err(DiscoveryError::Decode)?;
            let peer_index: BTreeMap<String, TailscalePeer> = status.Peer.into_iter().collect();
            // BTreeMap makes UI order stable across the daemon's hash-map iteration order.
            Ok(peer_index.into_values().filter(|peer| peer.Online).flat_map(|peer| {
                peer.TailscaleIPs.into_iter().filter_map(move |ip| {
                    let ip = ip.parse::<IpAddr>().ok()?;
                    if ip.is_loopback() || ip.is_unspecified() { return None; }
                    Some(DiscoveredComputer { name: peer.HostName.clone(), address: socket_address(ip, self.link_port) })
                })
            }).collect())
        })
    }
}

#[cfg(feature = "mdns")]
fn mdns_service_info(name: &str, fingerprint: &str, address: std::net::SocketAddr) -> Result<mdns_sd::ServiceInfo, DiscoveryError> {
    use std::collections::HashMap;
    if name.trim().is_empty() || name.len() > 63 || !address.ip().is_ipv4() || address.ip().is_loopback() || address.ip().is_unspecified() {
        return Err(DiscoveryError::Mdns("an mDNS advertisement needs a non-loopback IPv4 address and a short name".into()));
    }
    let host = format!("awui-{}-{}.local.", &fingerprint[..16], address.port());
    mdns_sd::ServiceInfo::new(MDNS_SERVICE_TYPE, name, &host, address.ip().to_string(), address.port(), HashMap::from([("fingerprint".to_string(), fingerprint.to_string())]))
        .map_err(|error| DiscoveryError::Mdns(error.to_string()))
}

/// Unregistering happens in `Drop`: closing a tab or redeeming a requester cannot leave a stale advertisement.
#[cfg(feature = "mdns")]
pub struct MdnsAdvertisement { daemon: mdns_sd::ServiceDaemon, fullname: String }
#[cfg(feature = "mdns")]
impl std::fmt::Debug for MdnsAdvertisement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_struct("MdnsAdvertisement").field("fullname", &self.fullname).finish_non_exhaustive() }
}
#[cfg(feature = "mdns")]
impl Drop for MdnsAdvertisement {
    fn drop(&mut self) {
        if self.daemon.unregister(&self.fullname).is_err() && std::env::var_os("AWUI_TESTING").is_none() { eprintln!("awui-link: could not unregister its temporary mDNS advertisement"); }
    }
}
#[cfg(feature = "mdns")]
pub trait MdnsRegistration: Send + Sync {
    fn register(&self, name: &str, fingerprint: &str, address: std::net::SocketAddr) -> Result<MdnsAdvertisement, DiscoveryError>;
}
#[cfg(feature = "mdns")]
#[derive(Debug, Default)]
pub struct MdnsService;
#[cfg(feature = "mdns")]
impl MdnsRegistration for MdnsService {
    fn register(&self, name: &str, fingerprint: &str, address: std::net::SocketAddr) -> Result<MdnsAdvertisement, DiscoveryError> {
        let service = mdns_service_info(name, fingerprint, address)?;
        let fullname = service.get_fullname().to_string();
        let daemon = mdns_sd::ServiceDaemon::new().map_err(|error| DiscoveryError::Mdns(error.to_string()))?;
        // Cleanup follows a failed registration just as it follows a successful one.
        let registration = MdnsAdvertisement { daemon: daemon.clone(), fullname: fullname.clone() };
        daemon.register(service).map_err(|error| DiscoveryError::Mdns(error.to_string()))?;
        Ok(registration)
    }
}

#[cfg(feature = "mdns")]
#[derive(Debug)]
pub struct MdnsProbe;
#[cfg(feature = "mdns")]
impl Discovery for MdnsProbe {
    fn discover(&self) -> Pin<Box<dyn Future<Output = Result<Vec<DiscoveredComputer>, DiscoveryError>> + Send + '_>> {
        Box::pin(async {
            let daemon = mdns_sd::ServiceDaemon::new().map_err(|error| DiscoveryError::Mdns(error.to_string()))?;
            let receiver = daemon.browse(MDNS_SERVICE_TYPE).map_err(|error| DiscoveryError::Mdns(error.to_string()))?;
            let deadline = tokio::time::Instant::now() + NEARBY_TIMEOUT;
            let mut computers = Vec::new();
            loop {
                match tokio::time::timeout_at(deadline, receiver.recv_async()).await {
                    Ok(Ok(mdns_sd::ServiceEvent::ServiceResolved(info))) => {
                        if info.fullname.len() > 512 {
                            continue;
                        }
                        let name = mdns_sd::instance_name_unescaped(&info.fullname);
                        if name.is_empty() || name.chars().count() > 128 { continue; }
                        let addresses = info.addresses.iter().flat_map(|ip| match ip {
                            mdns_sd::ScopedIp::V4(ip) => Some(IpAddr::V4(*ip.addr())),
                            mdns_sd::ScopedIp::V6(ip) => Some(IpAddr::V6(*ip.addr())),
                            _ => None,
                        }).collect::<Vec<_>>();
                        let addresses = discovered_addresses(&name, addresses, info.port, MAX_NEARBY_COMPUTERS);
                        if computers.len() + addresses.len() > MAX_NEARBY_COMPUTERS { break; }
                        computers.extend(addresses);
                    },
                    // The bounded browse is a best-effort hint, and its receiver closes during daemon shutdown.
                    Ok(Ok(_)) => {},
                    Ok(Err(_)) | Err(_) => break,
                }
            }
            let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
            let _ = daemon.shutdown();
            Ok(computers)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_are_bounded_literal_and_deterministic() {
        let input = ["192.0.2.2".parse().unwrap(), "127.0.0.1".parse().unwrap(), "0.0.0.0".parse().unwrap(), "192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap()];
        let computers = discovered_addresses("desk", input, 4784, 1);
        assert_eq!(computers.len(), 1);
        assert_eq!(computers[0].address, "192.0.2.1:4784");
    }
    #[cfg(feature = "mdns")]
    #[test]
    fn an_advertisement_cannot_silently_target_loopback() {
        assert!(mdns_service_info("desk", &"12".repeat(32), "127.0.0.1:4784".parse().unwrap()).is_err());
    }
}

fn socket_address(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(ip) => format!("{ip}:{port}"),
        IpAddr::V6(ip) => format!("[{ip}]:{port}"),
    }
}

#[derive(Debug, Deserialize)]
#[allow(non_snake_case)]
pub struct TailscaleStatus {
    #[serde(default)]
    Peer: BTreeMap<String, TailscalePeer>,
}

impl TailscaleStatus {
    /// Count local tailnet peers without making discovery's peer-address implementation public.
    pub fn peer_count(&self) -> usize { self.Peer.len() }
}

#[derive(Debug, Deserialize)]
#[allow(non_snake_case)]
struct TailscalePeer {
    #[serde(default)]
    HostName: String,
    #[serde(default)]
    TailscaleIPs: Vec<String>,
    #[serde(default)]
    Online: bool,
}

#[derive(Debug, Error)]
pub enum DiscoveryError {
    #[error("cannot run {program}")]
    Spawn { program: String, #[source] source: std::io::Error },
    #[error("Tailscale status did not finish within two seconds")]
    Timeout,
    #[error("Tailscale status exceeded its output cap")]
    TooLarge,
    #[error("Tailscale status returned nonzero status {status:?}")]
    CommandFailed { status: Option<i32> },
    #[error("Tailscale status was not valid JSON: {0}")]
    Decode(#[source] serde_json::Error),
    #[error("cannot read Tailscale output: {0}")]
    Read(#[source] std::io::Error),
    #[error("cannot wait for Tailscale: {0}")]
    Wait(#[source] std::io::Error),
    #[error("a Tailscale output stream closed before its result was read")]
    Exit,
    #[error("LAN discovery failed: {0}")]
    #[cfg(feature = "mdns")]
    Mdns(String),
    #[error("test process failed: {0}")]
    Test(String),
}
