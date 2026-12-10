//! Reachability hints, never trust decisions: Tailscale status supplies online addresses only.
//! The command runner is injected so tests never execute Tailscale or use a network.
use std::{collections::BTreeMap, future::Future, net::IpAddr, pin::Pin, process::Stdio, time::Duration};

use serde::Deserialize;
use thiserror::Error;
use tokio::process::Command;

pub const TAILSCALE_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_STATUS_BYTES: usize = 256 * 1024;
pub const LINK_PORT: u16 = 4784;
const COMMAND: &str = "tailscale";
const COMMAND_ARGS: [&str; 2] = ["status", "--json"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredComputer {
    pub name: String,
    /// Literal tailnet IP and link port, not an arbitrary URL accepted from status.
    pub address: String,
}

/// A discovery answer stays independent of the TLS pin and linking-grant logic.
pub trait Discovery: Send + Sync {
    fn discover(&self) -> Pin<Box<dyn Future<Output = Result<Vec<DiscoveredComputer>, DiscoveryError>> + Send + '_>>;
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
    #[error("test process failed: {0}")]
    Test(String),
}
